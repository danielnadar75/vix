use crate::app::{AppState, SidebarKind};
use crate::command::{Command, TablineFilter};
use crate::key::{Mode, MouseButton, MouseEvent, MouseKind};
use crate::layout_tree::{LayoutRect, SplitDragHandle};
use crate::lsp::ui_state::wrap_hover_lines;
use crate::osc::AgentState;
use crate::terminal_buf::BufferKind;
use serde::{Deserialize, Serialize};

const HOVER_POPUP_CHROME_ROWS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WorkspaceAreasRect {
    pub tabline: Option<LayoutRect>,
    pub explorer: Option<LayoutRect>,
    pub workspace: LayoutRect,
    pub status: LayoutRect,
    pub command: LayoutRect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SidebarLayoutRect {
    pub full: LayoutRect,
    pub tabs_row: Option<LayoutRect>,
    pub filter_row: Option<LayoutRect>,
    pub body: LayoutRect,
    pub footer_row: Option<LayoutRect>,
    pub divider: Option<LayoutRect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PaneInnerLayoutRect {
    pub pane: LayoutRect,
    pub header: Option<LayoutRect>,
    pub content: LayoutRect,
    pub gutter: LayoutRect,
    pub text: LayoutRect,
    pub gutter_digits: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PaneLayoutRect {
    pub pane: LayoutRect,
    pub gutter: LayoutRect,
    pub text: LayoutRect,
    pub status: LayoutRect,
    pub command: LayoutRect,
    pub gutter_digits: usize,
}

pub const SIDEBAR_TAB_LEADING: &str = "  ";
pub const SIDEBAR_TAB_SEP: &str = "  ";
pub const SIDEBAR_TABS: [(SidebarKind, &str); 4] = [
    (SidebarKind::Workspaces, "ws"),
    (SidebarKind::Files, "files"),
    (SidebarKind::Git, "git"),
    (SidebarKind::Agents, "inbox"),
];

pub fn layout_rect_contains(rect: LayoutRect, col: u16, row: u16) -> bool {
    rect.width > 0
        && rect.height > 0
        && col >= rect.x
        && col < rect.right()
        && row >= rect.y
        && row < rect.bottom()
}

pub fn compute_workspace_areas_full_rect(
    area: LayoutRect,
    explorer_visible: bool,
    tabline_visible: bool,
) -> WorkspaceAreasRect {
    let mut command = LayoutRect {
        x: area.x,
        y: area.bottom().saturating_sub(1),
        width: area.width,
        height: 1,
    };
    let mut status = LayoutRect {
        x: area.x,
        y: area.bottom().saturating_sub(2),
        width: area.width,
        height: 1,
    };

    if area.height == 0 {
        command.height = 0;
        status.height = 0;
        status.y = area.y;
        command.y = area.y;
    } else if area.height == 1 {
        status.height = 0;
        status.y = area.y;
    }

    let (tabline, content_y, workspace_height) = if tabline_visible && area.height >= 4 {
        (
            Some(LayoutRect {
                x: area.x,
                y: area.y,
                width: area.width,
                height: 1,
            }),
            area.y.saturating_add(1),
            area.height.saturating_sub(3),
        )
    } else {
        (None, area.y, area.height.saturating_sub(2))
    };

    let (explorer, workspace) = if explorer_visible && area.width >= 20 {
        let explorer_width = 28.min(area.width / 2);
        (
            Some(LayoutRect {
                x: area.x,
                y: content_y,
                width: explorer_width,
                height: workspace_height,
            }),
            LayoutRect {
                x: area.x.saturating_add(explorer_width),
                y: content_y,
                width: area.width.saturating_sub(explorer_width),
                height: workspace_height,
            },
        )
    } else {
        (
            None,
            LayoutRect {
                x: area.x,
                y: content_y,
                width: area.width,
                height: workspace_height,
            },
        )
    };

    WorkspaceAreasRect {
        tabline,
        explorer,
        workspace,
        status,
        command,
    }
}

pub fn compute_workspace_areas_with_explorer_rect(
    area: LayoutRect,
    explorer_visible: bool,
) -> WorkspaceAreasRect {
    compute_workspace_areas_full_rect(area, explorer_visible, false)
}

pub fn compute_workspace_areas_rect(area: LayoutRect) -> WorkspaceAreasRect {
    compute_workspace_areas_full_rect(area, false, false)
}

pub fn compute_sidebar_layout_rect(
    exp_rect: LayoutRect,
    transparent_bg: bool,
) -> SidebarLayoutRect {
    let (usable_w, divider) = if transparent_bg && exp_rect.width >= 2 && exp_rect.height > 0 {
        (
            exp_rect.width - 1,
            Some(LayoutRect {
                x: exp_rect.right() - 1,
                y: exp_rect.y,
                width: 1,
                height: exp_rect.height,
            }),
        )
    } else {
        (exp_rect.width, None)
    };

    if exp_rect.width == 0 || exp_rect.height == 0 {
        return SidebarLayoutRect {
            full: exp_rect,
            tabs_row: None,
            filter_row: None,
            body: LayoutRect {
                x: exp_rect.x,
                y: exp_rect.y,
                width: usable_w,
                height: 0,
            },
            footer_row: None,
            divider,
        };
    }

    let filter_row = if exp_rect.height >= 3 {
        Some(LayoutRect {
            x: exp_rect.x,
            y: exp_rect.y.saturating_add(1),
            width: usable_w,
            height: 1,
        })
    } else {
        None
    };

    let (tabs_row, body, footer_row) = match exp_rect.height {
        1 => (
            None,
            LayoutRect {
                x: exp_rect.x,
                y: exp_rect.y,
                width: usable_w,
                height: 1,
            },
            None,
        ),
        2 => (
            Some(LayoutRect {
                x: exp_rect.x,
                y: exp_rect.y,
                width: usable_w,
                height: 1,
            }),
            LayoutRect {
                x: exp_rect.x,
                y: exp_rect.y.saturating_add(1),
                width: usable_w,
                height: 1,
            },
            None,
        ),
        3 => (
            Some(LayoutRect {
                x: exp_rect.x,
                y: exp_rect.y,
                width: usable_w,
                height: 1,
            }),
            LayoutRect {
                x: exp_rect.x,
                y: exp_rect.y.saturating_add(2),
                width: usable_w,
                height: 1,
            },
            None,
        ),
        4 => (
            Some(LayoutRect {
                x: exp_rect.x,
                y: exp_rect.y,
                width: usable_w,
                height: 1,
            }),
            LayoutRect {
                x: exp_rect.x,
                y: exp_rect.y.saturating_add(2),
                width: usable_w,
                height: 1,
            },
            Some(LayoutRect {
                x: exp_rect.x,
                y: exp_rect.bottom() - 1,
                width: usable_w,
                height: 1,
            }),
        ),
        h => (
            Some(LayoutRect {
                x: exp_rect.x,
                y: exp_rect.y,
                width: usable_w,
                height: 1,
            }),
            LayoutRect {
                x: exp_rect.x,
                y: exp_rect.y.saturating_add(2),
                width: usable_w,
                height: h - 4,
            },
            Some(LayoutRect {
                x: exp_rect.x,
                y: exp_rect.bottom() - 1,
                width: usable_w,
                height: 1,
            }),
        ),
    };

    SidebarLayoutRect {
        full: exp_rect,
        tabs_row,
        filter_row,
        body,
        footer_row,
        divider,
    }
}

pub fn sidebar_tab_at_col_rect(tabs_row: LayoutRect, col: u16) -> Option<SidebarKind> {
    if tabs_row.width == 0 || tabs_row.height == 0 || col < tabs_row.x || col >= tabs_row.right() {
        return None;
    }
    let rel = (col - tabs_row.x) as usize;
    let sep_len = SIDEBAR_TAB_SEP.len();
    let sep_mid = sep_len.div_ceil(2);
    let mut cursor = SIDEBAR_TAB_LEADING.len();
    for (idx, &(kind, label)) in SIDEBAR_TABS.iter().enumerate() {
        let label_end = cursor + label.len();
        if idx + 1 == SIDEBAR_TABS.len() || rel < label_end + sep_mid {
            return Some(kind);
        }
        cursor = label_end + sep_len;
    }
    None
}

pub fn compute_pane_layout_with_header_rect(
    pane_rect: LayoutRect,
    line_count: usize,
    show_header: bool,
) -> PaneInnerLayoutRect {
    let (header, content) = if show_header && pane_rect.height >= 2 && pane_rect.width > 0 {
        (
            Some(LayoutRect {
                x: pane_rect.x,
                y: pane_rect.y,
                width: pane_rect.width,
                height: 1,
            }),
            LayoutRect {
                x: pane_rect.x,
                y: pane_rect.y.saturating_add(1),
                width: pane_rect.width,
                height: pane_rect.height.saturating_sub(1),
            },
        )
    } else {
        (None, pane_rect)
    };

    let gutter_digits = line_count.to_string().len().max(2);
    let gutter_width = (gutter_digits as u16 + 3).min(content.width);
    let gutter = LayoutRect {
        x: content.x,
        y: content.y,
        width: gutter_width,
        height: content.height,
    };
    let text = LayoutRect {
        x: content.x.saturating_add(gutter_width),
        y: content.y,
        width: content.width.saturating_sub(gutter_width),
        height: content.height,
    };

    PaneInnerLayoutRect {
        pane: pane_rect,
        header,
        content,
        gutter,
        text,
        gutter_digits,
    }
}

pub fn should_show_pane_header(state: &AppState, effective_pane_count: usize) -> bool {
    effective_pane_count > 1 || state.has_zoomed_pane()
}

pub fn compute_pane_layout_rect(pane_rect: LayoutRect, line_count: usize) -> PaneInnerLayoutRect {
    compute_pane_layout_with_header_rect(pane_rect, line_count, false)
}

pub fn compute_layout_rect(area: LayoutRect, line_count: usize) -> PaneLayoutRect {
    let areas = compute_workspace_areas_full_rect(area, false, true);
    let inner = compute_pane_layout_rect(areas.workspace, line_count);
    PaneLayoutRect {
        pane: inner.pane,
        gutter: inner.gutter,
        text: inner.text,
        status: areas.status,
        command: areas.command,
        gutter_digits: inner.gutter_digits,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IconColorRole {
    NormalAccent,
    GutterFg,
    SyntaxNumber,
    SyntaxOperator,
    SyntaxFunction,
    SyntaxType,
    InsertAccent,
    CommandAccent,
    SyntaxKeyword,
    SyntaxString,
    SyntaxConstant,
    SyntaxPunctuation,
}

pub fn resolve_entry_icon(
    is_dir: bool,
    expanded: bool,
    name: &str,
    icon_style: &str,
) -> (&'static str, IconColorRole) {
    if icon_style == "ascii" {
        if is_dir {
            return (
                if expanded { "▾ " } else { "▸ " },
                IconColorRole::NormalAccent,
            );
        }
        return ("  • ", IconColorRole::GutterFg);
    }

    if is_dir {
        return (
            if expanded {
                "▾ \u{f07c} "
            } else {
                "▸ \u{f07b} "
            },
            IconColorRole::NormalAccent,
        );
    }

    let lower = name.to_lowercase();
    match lower.as_str() {
        "cargo.toml" | "cargo.lock" => return ("  \u{e7a8} ", IconColorRole::SyntaxNumber),
        "go.mod" | "go.sum" => return ("  \u{e627} ", IconColorRole::SyntaxOperator),
        "dockerfile"
        | "docker-compose.yml"
        | "docker-compose.yaml"
        | "compose.yml"
        | "compose.yaml" => return ("  \u{f308} ", IconColorRole::SyntaxFunction),
        "makefile" | "cmakelists.txt" => return ("  \u{e673} ", IconColorRole::SyntaxType),
        ".gitignore" | ".gitmodules" | ".gitattributes" => {
            return ("  \u{e702} ", IconColorRole::InsertAccent);
        }
        "license" | "license.md" | "license.txt" => {
            return ("  \u{f2c2} ", IconColorRole::GutterFg);
        }
        "readme.md" | "readme" => return ("  \u{e73e} ", IconColorRole::SyntaxFunction),
        "package.json" | "package-lock.json" | "tsconfig.json" => {
            return ("  \u{e60b} ", IconColorRole::SyntaxType);
        }
        ".env" | ".env.local" | ".env.example" => {
            return ("  \u{f462} ", IconColorRole::CommandAccent);
        }
        _ => {}
    }

    if let Some(ext) = lower.rsplit('.').next()
        && lower != ext
    {
        match ext {
            "rs" => return ("  \u{e7a8} ", IconColorRole::SyntaxNumber),
            "go" => return ("  \u{e627} ", IconColorRole::SyntaxOperator),
            "ts" | "mts" | "cts" => return ("  \u{e628} ", IconColorRole::SyntaxFunction),
            "tsx" | "jsx" => return ("  \u{e7ba} ", IconColorRole::SyntaxOperator),
            "js" | "mjs" | "cjs" => return ("  \u{e74e} ", IconColorRole::CommandAccent),
            "py" => return ("  \u{e73c} ", IconColorRole::SyntaxType),
            "json" | "jsonc" => return ("  \u{e60b} ", IconColorRole::SyntaxType),
            "yaml" | "yml" => return ("  \u{e6a8} ", IconColorRole::SyntaxKeyword),
            "toml" => return ("  \u{e6b2} ", IconColorRole::SyntaxNumber),
            "md" | "markdown" => return ("  \u{e73e} ", IconColorRole::SyntaxFunction),
            "sh" | "bash" | "zsh" | "fish" => {
                return ("  \u{f489} ", IconColorRole::SyntaxString);
            }
            "html" | "htm" => return ("  \u{e736} ", IconColorRole::SyntaxNumber),
            "css" | "scss" | "sass" => return ("  \u{e749} ", IconColorRole::SyntaxFunction),
            "sql" => return ("  \u{e706} ", IconColorRole::SyntaxType),
            "c" | "h" => return ("  \u{e61e} ", IconColorRole::SyntaxFunction),
            "cpp" | "cc" | "cxx" | "hpp" => {
                return ("  \u{e61d} ", IconColorRole::SyntaxFunction);
            }
            "java" => return ("  \u{e738} ", IconColorRole::InsertAccent),
            "rb" => return ("  \u{e791} ", IconColorRole::InsertAccent),
            "lua" => return ("  \u{e620} ", IconColorRole::SyntaxFunction),
            "zig" => return ("  \u{e6a9} ", IconColorRole::SyntaxType),
            "lock" => return ("  \u{f023} ", IconColorRole::GutterFg),
            "log" | "txt" => return ("  \u{f15c} ", IconColorRole::GutterFg),
            "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "ico" => {
                return ("  \u{f1c5} ", IconColorRole::SyntaxKeyword);
            }
            "zip" | "tar" | "gz" | "bz2" | "xz" | "zst" => {
                return ("  \u{f1c6} ", IconColorRole::SyntaxConstant);
            }
            _ => {}
        }
    }

    ("  \u{f15b} ", IconColorRole::SyntaxPunctuation)
}

/// Group text into display clusters (base char + combining marks / variation selectors / ZWJ
/// emoji sequences) with `(byte_start, byte_end, display_width, cluster_str)`.
pub fn iter_display_clusters(s: &str) -> Vec<(usize, usize, usize, &str)> {
    let mut out = Vec::new();
    let mut iter = s.char_indices().peekable();
    while let Some((start, c)) = iter.next() {
        let mut end = start + c.len_utf8();
        if c.is_control() {
            let cluster = &s[start..end];
            let w = usize::from(c == '\t');
            out.push((start, end, w, cluster));
            continue;
        }
        let mut prev_was_zwj = c == '\u{200d}';
        while let Some(&(next_idx, nc)) = iter.peek() {
            if nc.is_control() {
                break;
            }
            let nw = unicode_width::UnicodeWidthChar::width(nc).unwrap_or(0);
            if prev_was_zwj {
                iter.next();
                end = next_idx + nc.len_utf8();
                prev_was_zwj = nc == '\u{200d}';
            } else if nc == '\u{200d}' {
                iter.next();
                end = next_idx + nc.len_utf8();
                prev_was_zwj = true;
            } else if nw == 0 {
                iter.next();
                end = next_idx + nc.len_utf8();
            } else {
                break;
            }
        }
        let cluster = &s[start..end];
        let w = unicode_width::UnicodeWidthStr::width(cluster);
        out.push((start, end, w, cluster));
    }
    out
}

fn collect_sanitized_clusters(clusters: &[(usize, usize, usize, &str)], cap: usize) -> String {
    let mut out = String::with_capacity(cap);
    for &(_, _, w, cl) in clusters {
        if w == 0 && cl.chars().all(char::is_control) {
            continue;
        }
        if cl == "\t" {
            out.push(' ');
        } else {
            out.push_str(cl);
        }
    }
    out
}

pub fn truncate_to_width(s: &str, max_w: usize) -> String {
    if max_w == 0 {
        return String::new();
    }
    let clusters = iter_display_clusters(s);
    let total_w: usize = clusters.iter().map(|&(_, _, w, _)| w).sum();
    if total_w <= max_w {
        return collect_sanitized_clusters(&clusters, s.len());
    }
    let trimmed = s.trim_end();
    if trimmed.len() < s.len() {
        let trimmed_clusters = iter_display_clusters(trimmed);
        let trimmed_w: usize = trimmed_clusters.iter().map(|&(_, _, w, _)| w).sum();
        if trimmed_w <= max_w {
            return collect_sanitized_clusters(&trimmed_clusters, trimmed.len());
        }
    }
    let mut out = String::new();
    let mut cur_w = 0usize;
    let limit = max_w.saturating_sub(1);
    for (_, _, w, cl) in clusters {
        if w == 0 && cl.chars().all(char::is_control) {
            continue;
        }
        if cur_w + w > limit {
            break;
        }
        cur_w += w;
        if cl == "\t" {
            out.push(' ');
        } else {
            out.push_str(cl);
        }
    }
    out.push('…');
    out
}

/// Collapse multi-line or tab-containing strings into a single line without control characters.
pub fn sanitize_single_line(s: &str) -> String {
    s.lines()
        .map(|l| {
            l.chars()
                .filter_map(|c| {
                    if c == '\t' {
                        Some(' ')
                    } else if c.is_control() {
                        None
                    } else {
                        Some(c)
                    }
                })
                .collect::<String>()
        })
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Truncate a sequence of `(text, style)` segments to `max_w` display columns, preserving styles
/// and never splitting multi-byte UTF-8 characters, CJK wide chars, combining marks, or ZWJ emoji.
pub fn truncate_styled_segments<S: Copy>(
    segments: Vec<(String, S)>,
    max_w: usize,
    default_style: S,
) -> Vec<(String, S)> {
    if max_w == 0 {
        return Vec::new();
    }
    let total_w: usize = segments
        .iter()
        .flat_map(|(txt, _)| iter_display_clusters(txt.as_str()))
        .map(|(_, _, w, _)| w)
        .sum();
    let needs_ellipsis = total_w > max_w;
    let limit = if needs_ellipsis {
        max_w.saturating_sub(1)
    } else {
        max_w
    };

    let mut out = Vec::new();
    let mut used_w = 0usize;
    let mut ellipsis_style = default_style;

    'outer: for (txt, style) in segments {
        ellipsis_style = style;
        let mut buf = String::new();
        for (_, _, w, cluster) in iter_display_clusters(txt.as_str()) {
            if w == 0 && cluster.chars().all(char::is_control) {
                continue;
            }
            if used_w + w > limit {
                if !buf.is_empty() {
                    out.push((buf, style));
                }
                break 'outer;
            }
            used_w += w;
            if cluster == "\t" {
                buf.push(' ');
            } else {
                buf.push_str(cluster);
            }
        }
        if !buf.is_empty() {
            out.push((buf, style));
        }
    }
    if needs_ellipsis {
        out.push(("…".to_string(), ellipsis_style));
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TablineBg {
    Crust,
    Base,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TablineFg {
    Primary,
    Secondary,
    Muted,
    NormalAccent,
    CommandAccent,
    TerminalAccent,
    AgentsAccent,
    ErrorFg,
    DiffAddFg,
    Icon(IconColorRole),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TablineStyle {
    pub fg: TablineFg,
    pub bg: TablineBg,
    pub bold: bool,
    pub italic: bool,
}

impl TablineStyle {
    const fn crust_muted() -> Self {
        Self {
            fg: TablineFg::Muted,
            bg: TablineBg::Crust,
            bold: false,
            italic: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TablineSpan {
    pub text: String,
    pub style: TablineStyle,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TablineHitLayout {
    pub prefix_end_col: u16,
    pub pills: Vec<(u16, u16, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TablinePlan {
    pub spans: Vec<TablineSpan>,
    pub hit_layout: TablineHitLayout,
}

struct RenderedTabPill {
    is_active: bool,
    summary_index: Option<usize>,
    spans: Vec<(String, TablineStyle)>,
}

fn segment_list_width(list: &[(String, TablineStyle)]) -> usize {
    list.iter()
        .map(|(txt, _)| unicode_width::UnicodeWidthStr::width(txt.as_str()))
        .sum()
}

pub fn build_tabline_plan(state: &AppState, tab_rect: LayoutRect) -> TablinePlan {
    if tab_rect.width == 0 || tab_rect.height == 0 {
        return TablinePlan {
            spans: Vec::new(),
            hit_layout: TablineHitLayout {
                prefix_end_col: tab_rect.x,
                pills: Vec::new(),
            },
        };
    }

    let sidebar_visible = state.sidebar != SidebarKind::None || state.explorer.visible;
    let sidebar_width = compute_workspace_areas_full_rect(
        LayoutRect {
            x: tab_rect.x,
            y: tab_rect.y,
            width: tab_rect.width,
            height: 4,
        },
        sidebar_visible,
        true,
    )
    .explorer
    .map_or(0, |r| r.width);

    let crust_muted = TablineStyle::crust_muted();
    let max_w = tab_rect.width as usize;
    let mut prefix_spans: Vec<(String, TablineStyle)> = Vec::new();

    if max_w >= 36 {
        let root_name = state.effective_workspace_name();
        let branch = state.git.branch.trim();
        let all_summaries = state.buffer_summaries();
        let bg_urgent = all_summaries
            .iter()
            .filter(|b| {
                !b.is_active
                    && (b.needs_attention
                        || matches!(
                            b.agent_status,
                            Some(AgentState::Blocked | AgentState::Error)
                        ))
            })
            .count()
            + state.cross_workspace_urgent_count;

        let mut suffix_spans: Vec<(String, TablineStyle)> = Vec::new();
        if let Some((idx, total)) = state.workspace_slot_pos
            && total > 1
        {
            suffix_spans.push((format!(" [{idx}/{total}]"), crust_muted));
        }
        if bg_urgent > 0 {
            let dot = if state.icon_style == "ascii" {
                "*"
            } else {
                "•"
            };
            suffix_spans.push((
                format!(" {dot}"),
                TablineStyle {
                    fg: TablineFg::CommandAccent,
                    bg: TablineBg::Crust,
                    bold: true,
                    italic: false,
                },
            ));
            suffix_spans.push((
                format!(" {bg_urgent}"),
                TablineStyle {
                    fg: TablineFg::Secondary,
                    bg: TablineBg::Crust,
                    bold: false,
                    italic: false,
                },
            ));
        }

        let name_spans = vec![(
            format!("  {root_name}"),
            TablineStyle {
                fg: TablineFg::Primary,
                bg: TablineBg::Crust,
                bold: true,
                italic: false,
            },
        )];
        let branch_spans = if !branch.is_empty() {
            vec![(format!(" {branch}"), crust_muted)]
        } else {
            Vec::new()
        };

        let target_cap = if sidebar_width > 0 && (sidebar_width as usize) < max_w.saturating_sub(12)
        {
            (sidebar_width as usize).saturating_sub(1)
        } else {
            (max_w / 3).max(26).min(max_w.saturating_sub(12))
        };
        let suffix_w = segment_list_width(&suffix_spans);
        let name_budget = target_cap.saturating_sub(suffix_w).max(6);
        let mut ws_spans = truncate_styled_segments(name_spans, name_budget, crust_muted);
        let used_name = segment_list_width(&ws_spans);
        if !branch_spans.is_empty() && used_name + suffix_w + 3 < target_cap {
            let branch_budget = target_cap.saturating_sub(used_name + suffix_w);
            ws_spans.extend(truncate_styled_segments(
                branch_spans,
                branch_budget,
                crust_muted,
            ));
        }
        ws_spans.extend(suffix_spans);

        if sidebar_width > 0 && (sidebar_width as usize) < max_w.saturating_sub(12) {
            let target_w = sidebar_width as usize;
            let clipped =
                truncate_styled_segments(ws_spans, target_w.saturating_sub(1), crust_muted);
            let used = segment_list_width(&clipped);
            prefix_spans.extend(clipped);
            if used < target_w {
                prefix_spans.push((" ".repeat(target_w - used), crust_muted));
            }
        } else {
            let clipped = truncate_styled_segments(ws_spans, target_cap, crust_muted);
            prefix_spans.extend(clipped);
            prefix_spans.push(("  ".to_string(), crust_muted));
        }
    }

    if state.tabline_filter != TablineFilter::All {
        prefix_spans.push((
            format!(" [{}] ", state.tabline_filter.label()),
            TablineStyle {
                fg: TablineFg::AgentsAccent,
                bg: TablineBg::Crust,
                bold: true,
                italic: false,
            },
        ));
        prefix_spans.push((" ".to_string(), crust_muted));
    }

    let visible_tabs = state.visible_tab_summaries();
    let tab_summaries = if visible_tabs.is_empty() && state.tabline_filter == TablineFilter::All {
        state.tab_summaries()
    } else {
        visible_tabs
    };

    let mut rendered_tabs: Vec<RenderedTabPill> = Vec::new();
    if tab_summaries.is_empty() {
        rendered_tabs.push(RenderedTabPill {
            is_active: false,
            summary_index: None,
            spans: vec![("  (none)  ".to_string(), crust_muted)],
        });
    }

    for (tab_idx, summary) in tab_summaries.into_iter().enumerate() {
        let label = if summary.is_custom_title {
            sanitize_single_line(&summary.display_name)
        } else if summary.display_name.is_empty() || summary.display_name == "[No Name]" {
            "[No Name]".to_string()
        } else if summary.primary_kind == BufferKind::File {
            let raw_base = std::path::Path::new(&summary.display_name)
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| !n.is_empty())
                .unwrap_or(&summary.display_name);
            sanitize_single_line(raw_base)
        } else {
            sanitize_single_line(&summary.display_name)
        };

        let tab_bg = if summary.is_active {
            TablineBg::Base
        } else {
            TablineBg::Crust
        };
        let label_style = TablineStyle {
            fg: if summary.is_active {
                TablineFg::Primary
            } else {
                TablineFg::Muted
            },
            bg: tab_bg,
            bold: summary.is_active,
            italic: summary.is_preview,
        };

        let mut tab_spans = vec![("  ".to_string(), label_style)];
        if state.is_leader_pending() && tab_idx < 9 {
            tab_spans.push((
                format!("{} ", summary.index),
                TablineStyle {
                    fg: TablineFg::CommandAccent,
                    bg: tab_bg,
                    bold: true,
                    italic: false,
                },
            ));
        }

        match summary.primary_kind {
            BufferKind::Agent => {
                let (dot, dot_fg) = match summary.agent_status {
                    Some(AgentState::Blocked) => ("!", TablineFg::CommandAccent),
                    Some(AgentState::Error) => ("✖", TablineFg::ErrorFg),
                    Some(AgentState::Working) => ("◐", TablineFg::TerminalAccent),
                    Some(AgentState::Done) => ("✓", TablineFg::DiffAddFg),
                    Some(AgentState::Idle) | None => {
                        if summary.needs_attention {
                            ("!", TablineFg::CommandAccent)
                        } else {
                            ("○", TablineFg::Muted)
                        }
                    }
                };
                let exited = if summary.exited.is_some() { " [x]" } else { "" };
                tab_spans.push((
                    format!("{dot} "),
                    TablineStyle {
                        fg: dot_fg,
                        bg: tab_bg,
                        bold: true,
                        italic: false,
                    },
                ));
                tab_spans.push((format!("{label}{exited}"), label_style));
            }
            BufferKind::Terminal => {
                let shell_icon = if state.icon_style == "ascii" {
                    ">_"
                } else {
                    "\u{f489}"
                };
                let shell_fg = if summary.needs_attention {
                    TablineFg::CommandAccent
                } else {
                    TablineFg::TerminalAccent
                };
                let attn = if summary.needs_attention { "!" } else { "" };
                let exited = if summary.exited.is_some() { " [x]" } else { "" };
                tab_spans.push((
                    format!("{shell_icon}{attn} "),
                    TablineStyle {
                        fg: shell_fg,
                        bg: tab_bg,
                        bold: true,
                        italic: false,
                    },
                ));
                tab_spans.push((format!("{label}{exited}"), label_style));
            }
            BufferKind::File => {
                if state.icon_style != "ascii" {
                    let (raw_glyph, role) =
                        resolve_entry_icon(false, false, &label, &state.icon_style);
                    let glyph = raw_glyph.trim();
                    if !glyph.is_empty() {
                        tab_spans.push((
                            format!("{glyph} "),
                            TablineStyle {
                                fg: TablineFg::Icon(role),
                                bg: tab_bg,
                                bold: false,
                                italic: false,
                            },
                        ));
                    }
                }
                tab_spans.push((label, label_style));
            }
        }

        if summary.is_dirty {
            let dirty_mark = if state.icon_style == "ascii" {
                " *"
            } else {
                " •"
            };
            tab_spans.push((
                dirty_mark.to_string(),
                TablineStyle {
                    fg: TablineFg::CommandAccent,
                    bg: tab_bg,
                    bold: true,
                    italic: false,
                },
            ));
        }

        if summary.pane_count > 1 {
            tab_spans.push((
                format!(" +{}", summary.pane_count - 1),
                TablineStyle {
                    fg: TablineFg::Muted,
                    bg: tab_bg,
                    bold: false,
                    italic: false,
                },
            ));
        }

        if summary.is_zoomed {
            let zoom_mark = if state.icon_style == "ascii" {
                " [Z]"
            } else {
                " ⤢"
            };
            tab_spans.push((
                zoom_mark.to_string(),
                TablineStyle {
                    fg: TablineFg::NormalAccent,
                    bg: tab_bg,
                    bold: true,
                    italic: false,
                },
            ));
        }

        tab_spans.push(("  ".to_string(), label_style));
        rendered_tabs.push(RenderedTabPill {
            is_active: summary.is_active,
            summary_index: Some(summary.index),
            spans: tab_spans,
        });
    }

    let prefix_w = segment_list_width(&prefix_spans);
    let tab_widths: Vec<usize> = rendered_tabs
        .iter()
        .map(|pill| segment_list_width(&pill.spans))
        .collect();
    let active_tab_idx = rendered_tabs
        .iter()
        .position(|pill| pill.is_active)
        .unwrap_or(0);

    let mut start_tab = 0usize;
    if active_tab_idx > 0 && max_w > prefix_w + 4 {
        let tab_budget = max_w - prefix_w;
        let mut needed: usize =
            tab_widths[..=active_tab_idx].iter().sum::<usize>() + active_tab_idx;
        while start_tab < active_tab_idx {
            let lead_w = if start_tab > 0 { 2 } else { 0 };
            if needed + lead_w <= tab_budget {
                break;
            }
            needed = needed.saturating_sub(tab_widths[start_tab] + 1);
            start_tab += 1;
        }
    }

    let mut cur_w = prefix_w;
    let mut all_spans = prefix_spans;
    if start_tab > 0 {
        all_spans.push(("… ".to_string(), crust_muted));
        cur_w += 2;
    }

    let mut raw_pills: Vec<(usize, usize, usize)> = Vec::new();
    for (offset, pill) in rendered_tabs.into_iter().skip(start_tab).enumerate() {
        if offset > 0 {
            all_spans.push((" ".to_string(), crust_muted));
            cur_w += 1;
        }
        let pill_start_rel = cur_w;
        let pill_w = segment_list_width(&pill.spans);
        cur_w += pill_w;
        if let Some(summary_index) = pill.summary_index
            && pill_w > 0
        {
            raw_pills.push((pill_start_rel, cur_w, summary_index));
        }
        all_spans.extend(pill.spans);
    }

    let clipped_segments = truncate_styled_segments(all_spans, max_w, crust_muted);
    let actual_rendered_w = segment_list_width(&clipped_segments);
    let prefix_end_col = tab_rect
        .x
        .saturating_add(prefix_w.min(actual_rendered_w) as u16)
        .min(tab_rect.right());
    let visible_limit = if cur_w > max_w {
        actual_rendered_w.saturating_sub(1)
    } else {
        actual_rendered_w
    };

    let mut pills = Vec::with_capacity(raw_pills.len());
    for (start_rel, end_rel, summary_index) in raw_pills {
        if start_rel >= visible_limit {
            break;
        }
        let start_col = tab_rect
            .x
            .saturating_add(start_rel.min(actual_rendered_w) as u16)
            .min(tab_rect.right());
        let end_col = tab_rect
            .x
            .saturating_add(end_rel.min(actual_rendered_w) as u16)
            .min(tab_rect.right());
        if start_col < end_col {
            pills.push((start_col, end_col, summary_index));
        }
    }

    let spans = clipped_segments
        .into_iter()
        .map(|(text, style)| TablineSpan { text, style })
        .collect();

    TablinePlan {
        spans,
        hit_layout: TablineHitLayout {
            prefix_end_col,
            pills,
        },
    }
}

pub fn compute_tabline_hit_layout_rect(state: &AppState, tab_rect: LayoutRect) -> TablineHitLayout {
    build_tabline_plan(state, tab_rect).hit_layout
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MouseDragState {
    pub active_drag: Option<SplitDragHandle>,
    pub pending_horizontal: Option<(SplitDragHandle, u16)>,
}

fn exit_transient_mode_for_focus(state: &mut AppState) {
    match state.mode {
        Mode::Insert => {
            let _ = state.dispatch(Command::ExitInsertMode);
        }
        Mode::Terminal => {
            let _ = state.dispatch(Command::ExitTerminalMode);
        }
        Mode::Visual | Mode::VisualLine | Mode::VisualBlock => {
            let _ = state.dispatch(Command::ExitVisual);
        }
        Mode::Command => {
            let _ = state.dispatch(Command::CancelCommandMode);
        }
        Mode::Search => {
            let _ = state.dispatch(Command::CancelSearch);
        }
        _ => {}
    }
}

fn handle_sidebar_tab_click(state: &mut AppState, target: SidebarKind) -> bool {
    match target {
        SidebarKind::Files => {
            let files_active = state.sidebar == SidebarKind::Files
                || (state.sidebar == SidebarKind::None && state.explorer.visible);
            if files_active {
                if state.mode == Mode::Explorer {
                    return false;
                }
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(Command::FocusExplorer);
                true
            } else {
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(Command::ToggleExplorer);
                true
            }
        }
        SidebarKind::Git => {
            if state.sidebar == SidebarKind::Git {
                if state.mode == Mode::GitSidebar {
                    return false;
                }
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(Command::FocusGitSidebar);
                true
            } else {
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(Command::ToggleGit);
                true
            }
        }
        SidebarKind::Agents => {
            if state.sidebar == SidebarKind::Agents {
                if state.mode == Mode::AgentsSidebar {
                    return false;
                }
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(Command::ToggleAgentsPanel);
                let _ = state.dispatch(Command::ToggleAgentsPanel);
                true
            } else {
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(Command::ToggleAgentsPanel);
                true
            }
        }
        SidebarKind::Workspaces => {
            if state.sidebar == SidebarKind::Workspaces && state.mode == Mode::WorkspacesSidebar {
                return false;
            }
            exit_transient_mode_for_focus(state);
            let _ = state.dispatch(Command::ToggleWorkspacesSidebar);
            true
        }
        SidebarKind::None => false,
    }
}

pub(crate) fn sync_app_viewport_area(state: &mut AppState, terminal_area: LayoutRect) {
    let sidebar_visible = state.sidebar != SidebarKind::None || state.explorer.visible;
    let areas = compute_workspace_areas_full_rect(terminal_area, sidebar_visible, state.tabline);

    if let (true, Some(r)) = (
        state.sidebar == SidebarKind::Files || state.explorer.visible,
        areas.explorer,
    ) {
        let sl = compute_sidebar_layout_rect(r, state.transparent_bg);
        state.explorer.set_viewport_height(sl.body.height as usize);
    }

    if state.sidebar == SidebarKind::Git || state.git.active {
        let sidebar_h = areas
            .explorer
            .map(|r| {
                compute_sidebar_layout_rect(r, state.transparent_bg)
                    .body
                    .height as usize
            })
            .unwrap_or(0);
        let diff_w = areas.workspace.width as usize;
        let diff_h = areas
            .workspace
            .height
            .saturating_sub(u16::from(areas.workspace.height >= 2)) as usize;
        state.git.set_viewport_sizes(sidebar_h, diff_w, diff_h);
    }

    if let (true, Some(r)) = (state.sidebar == SidebarKind::Agents, areas.explorer) {
        let sl = compute_sidebar_layout_rect(r, state.transparent_bg);
        state
            .agents_panel
            .set_viewport_height(sl.body.height as usize);
    }

    if let (true, Some(r)) = (state.sidebar == SidebarKind::Workspaces, areas.explorer) {
        let sl = compute_sidebar_layout_rect(r, state.transparent_bg);
        state
            .workspaces_sidebar
            .set_viewport_height(sl.body.height as usize);
    }

    let ws_rect = areas.workspace;
    state.set_workspace_area(ws_rect);

    let pane_rects = state.effective_pane_rects(ws_rect);
    let show_header = should_show_pane_header(state, pane_rects.len());
    let mut pane_inner_sizes = Vec::with_capacity(pane_rects.len());
    for &(pane_id, lr) in &pane_rects {
        let line_count = state
            .pane_view(pane_id)
            .map(|v| v.buffer.line_count())
            .unwrap_or(1);
        let inner = compute_pane_layout_with_header_rect(lr, line_count, show_header);
        state.set_pane_viewport_size(pane_id, inner.text.width, inner.text.height);
        pane_inner_sizes.push((pane_id, inner.content.width, inner.content.height));
    }

    state.sync_terminal_sizes(&pane_inner_sizes);

    if let Some(hover) = state.hover_popup.as_ref() {
        let mut hover_lines_len = 0;
        let mut best_space = 0;

        if let Some((_, lr)) = pane_rects.iter().find(|(id, _)| *id == state.active_pane)
            && let Some(view) = state.pane_view(state.active_pane)
        {
            let inner =
                compute_pane_layout_with_header_rect(*lr, view.buffer.line_count(), show_header);
            if let Some((_, cy)) = state.pane_cursor_screen_pos(
                state.active_pane,
                inner.text.width as usize,
                inner.text.height as usize,
            ) {
                let cursor_screen_y = inner.text.y.saturating_add(cy);
                let max_w = (lr.width as usize).saturating_sub(4).clamp(10, 100);
                let wrapped = wrap_hover_lines(&hover.lines, max_w);
                hover_lines_len = wrapped.len();

                let desired_h = (hover_lines_len + HOVER_POPUP_CHROME_ROWS) as u16;
                let space_above = cursor_screen_y.saturating_sub(inner.content.y);
                let space_below = inner
                    .content
                    .bottom()
                    .saturating_sub(cursor_screen_y.saturating_add(1));

                best_space = if space_below >= desired_h {
                    space_below
                } else if space_above >= desired_h {
                    space_above
                } else if space_below >= space_above {
                    space_below
                } else {
                    space_above
                } as usize;
            }
        }

        if let Some(hover) = state.hover_popup.as_mut() {
            let popup_h = (hover_lines_len + HOVER_POPUP_CHROME_ROWS).min(best_space);
            let content_h = popup_h.saturating_sub(HOVER_POPUP_CHROME_ROWS);
            hover.max_scroll = Some(hover_lines_len.saturating_sub(content_h));
        }
    }
}

pub(crate) fn route_app_mouse_event(
    state: &mut AppState,
    m: MouseEvent,
    terminal_area: LayoutRect,
    drag: &mut MouseDragState,
) -> bool {
    if state.has_modal_prompt() {
        *drag = MouseDragState::default();
        return false;
    }

    let sidebar_visible = state.sidebar != SidebarKind::None || state.explorer.visible;
    let areas = compute_workspace_areas_full_rect(terminal_area, sidebar_visible, state.tabline);
    let ws_rect = areas.workspace;

    if matches!(m.kind, MouseKind::Up(MouseButton::Left)) {
        let had_active = drag.active_drag.take().is_some();
        let had_pending = drag.pending_horizontal.take().is_some();
        if had_active || had_pending {
            return false;
        }
    }

    if matches!(m.kind, MouseKind::Drag(MouseButton::Left)) {
        if let Some((_, down_row)) = drag.pending_horizontal.as_ref() {
            if m.row != *down_row {
                if let Some((handle, _)) = drag.pending_horizontal.take() {
                    drag.active_drag = Some(handle);
                }
            } else {
                return false;
            }
        }
        if let Some(ref handle) = drag.active_drag {
            if !state.git.active {
                let prev_layout = state.layout.clone();
                let _ = state.dispatch(Command::DragSplit {
                    area: ws_rect,
                    handle: handle.clone(),
                    col: m.col,
                    row: m.row,
                });
                if state.layout != prev_layout {
                    sync_app_viewport_area(state, terminal_area);
                    return true;
                }
            }
            return false;
        }
    }

    if matches!(m.kind, MouseKind::Down(MouseButton::Left)) {
        drag.active_drag = None;
        drag.pending_horizontal = None;
    }

    if let Some(tab_rect) = areas.tabline
        && layout_rect_contains(tab_rect, m.col, m.row)
    {
        if !matches!(m.kind, MouseKind::Down(MouseButton::Left)) {
            return false;
        }
        let hit = compute_tabline_hit_layout_rect(state, tab_rect);
        if hit.prefix_end_col > tab_rect.x && m.col < hit.prefix_end_col {
            return handle_sidebar_tab_click(state, SidebarKind::Workspaces);
        }
        for (start, end, tab_idx_1based) in hit.pills {
            if m.col >= start && m.col < end {
                let in_sidebar_mode = matches!(
                    state.mode,
                    Mode::Explorer
                        | Mode::GitSidebar
                        | Mode::AgentsSidebar
                        | Mode::WorkspacesSidebar
                );
                if state.sidebar == SidebarKind::Git && state.git.active {
                    let _ = state.dispatch(Command::ToggleGit);
                }
                state.key_mapper.clear_pending();
                let _ = state.dispatch(Command::SelectTabByIndex(tab_idx_1based));
                if state
                    .terminal
                    .as_ref()
                    .is_some_and(|t| t.meta.exited.is_none())
                {
                    let _ = state.dispatch(Command::EnterTerminalMode);
                } else if in_sidebar_mode
                    || matches!(
                        state.mode,
                        Mode::Explorer
                            | Mode::GitSidebar
                            | Mode::AgentsSidebar
                            | Mode::WorkspacesSidebar
                            | Mode::Terminal
                    )
                {
                    exit_transient_mode_for_focus(state);
                    let _ = state.dispatch(Command::FocusEditor);
                }
                return true;
            }
        }
        return false;
    }

    if let Some(exp_rect) = areas.explorer
        && layout_rect_contains(exp_rect, m.col, m.row)
    {
        let sl = compute_sidebar_layout_rect(exp_rect, state.transparent_bg);
        if matches!(m.kind, MouseKind::Down(MouseButton::Left))
            && let Some(tabs_row) = sl.tabs_row
            && layout_rect_contains(tabs_row, m.col, m.row)
        {
            if let Some(target) = sidebar_tab_at_col_rect(tabs_row, m.col) {
                return handle_sidebar_tab_click(state, target);
            }
            return false;
        }
        return state.handle_sidebar_mouse(m.kind);
    }

    if state.git.active && layout_rect_contains(areas.workspace, m.col, m.row) {
        return state.handle_git_diff_mouse(m.kind);
    }

    if layout_rect_contains(areas.workspace, m.col, m.row)
        && !state.has_zoomed_pane()
        && let Some(div_handle) = state
            .layout
            .hit_test_vertical_divider(ws_rect, m.col, m.row)
    {
        if matches!(m.kind, MouseKind::Down(MouseButton::Left)) {
            drag.active_drag = Some(div_handle);
        }
        return false;
    }

    let pane_rects = state.effective_pane_rects(ws_rect);
    let show_header = should_show_pane_header(state, pane_rects.len());
    for (pane_id, lr) in pane_rects {
        let line_count = state
            .pane_view(pane_id)
            .map(|v| v.buffer.line_count())
            .unwrap_or(1);
        let inner = compute_pane_layout_with_header_rect(lr, line_count, show_header);
        if let Some(header) = inner.header
            && layout_rect_contains(header, m.col, m.row)
        {
            if !matches!(m.kind, MouseKind::Down(MouseButton::Left)) {
                return false;
            }
            if !state.has_zoomed_pane()
                && let Some(seam_handle) =
                    state.layout.hit_test_horizontal_seam(ws_rect, m.col, m.row)
            {
                drag.pending_horizontal = Some((seam_handle, m.row));
            }
            let in_sidebar_mode = matches!(
                state.mode,
                Mode::Explorer | Mode::GitSidebar | Mode::AgentsSidebar | Mode::WorkspacesSidebar
            );
            if pane_id == state.active_pane && !in_sidebar_mode {
                return false;
            }
            if pane_id != state.active_pane {
                state.focus_pane(pane_id);
            }
            if state
                .terminal
                .as_ref()
                .is_some_and(|t| t.meta.exited.is_none())
            {
                let _ = state.dispatch(Command::EnterTerminalMode);
            } else if in_sidebar_mode || state.mode == Mode::Terminal {
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(Command::FocusEditor);
            }
            return true;
        }
        if layout_rect_contains(inner.content, m.col, m.row) {
            let rel_col = m.col.saturating_sub(inner.content.x).saturating_add(1);
            let rel_row = m.row.saturating_sub(inner.content.y).saturating_add(1);
            return state.handle_pane_mouse(pane_id, m.kind, rel_col, rel_row, m.modifiers);
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::Buffer;
    use crate::command::{InsertPosition, Motion};
    use crate::config::Config;
    use crate::key::{KeyCode, KeyEvent, Modifiers};
    use crate::layout_tree::SplitAxis;
    use crate::lsp::ui_state::HoverPopupState;
    use crate::terminal_buf::TerminalSession;
    use crate::workspace_hub::WorkspaceHub;

    #[test]
    fn workspace_sidebar_and_pane_rect_math_handles_normal_transparent_and_tiny_sizes() {
        // 0x0 and 1x1 tiny terminal areas never panic or underflow
        let w_0x0 = compute_workspace_areas_full_rect(
            LayoutRect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            true,
            true,
        );
        assert_eq!(w_0x0.tabline, None);
        assert_eq!(w_0x0.explorer, None);
        assert_eq!(
            w_0x0.workspace,
            LayoutRect {
                x: 0,
                y: 0,
                width: 0,
                height: 0
            }
        );
        assert_eq!(w_0x0.status.height, 0);
        assert_eq!(w_0x0.command.height, 0);

        let w_1x1 = compute_workspace_areas_full_rect(
            LayoutRect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            true,
            true,
        );
        assert_eq!(w_1x1.tabline, None);
        assert_eq!(w_1x1.explorer, None);
        assert_eq!(w_1x1.workspace.height, 0);
        assert_eq!(w_1x1.status.height, 0);
        assert_eq!(
            w_1x1.command,
            LayoutRect {
                x: 0,
                y: 0,
                width: 1,
                height: 1
            }
        );

        // 16x24 narrow width hides explorer (< 20 cols)
        let w_16x24 = compute_workspace_areas_full_rect(
            LayoutRect {
                x: 0,
                y: 0,
                width: 16,
                height: 24,
            },
            true,
            true,
        );
        assert_eq!(
            w_16x24.tabline,
            Some(LayoutRect {
                x: 0,
                y: 0,
                width: 16,
                height: 1
            })
        );
        assert_eq!(w_16x24.explorer, None);
        assert_eq!(
            w_16x24.workspace,
            LayoutRect {
                x: 0,
                y: 1,
                width: 16,
                height: 21
            }
        );

        // 80x3 short height disables tabline (< 4 rows)
        let w_80x3 = compute_workspace_areas_full_rect(
            LayoutRect {
                x: 0,
                y: 0,
                width: 80,
                height: 3,
            },
            false,
            true,
        );
        assert_eq!(w_80x3.tabline, None);
        assert_eq!(
            w_80x3.workspace,
            LayoutRect {
                x: 0,
                y: 0,
                width: 80,
                height: 1
            }
        );
        assert_eq!(
            w_80x3.status,
            LayoutRect {
                x: 0,
                y: 1,
                width: 80,
                height: 1
            }
        );
        assert_eq!(
            w_80x3.command,
            LayoutRect {
                x: 0,
                y: 2,
                width: 80,
                height: 1
            }
        );

        // 100x24 normal with sidebar + tabline: opaque vs transparent sidebar layout
        let w_100x24 = compute_workspace_areas_full_rect(
            LayoutRect {
                x: 0,
                y: 0,
                width: 100,
                height: 24,
            },
            true,
            true,
        );
        let exp = w_100x24.explorer.expect("expected 28-col explorer");
        assert_eq!(
            exp,
            LayoutRect {
                x: 0,
                y: 1,
                width: 28,
                height: 21
            }
        );
        assert_eq!(
            w_100x24.workspace,
            LayoutRect {
                x: 28,
                y: 1,
                width: 72,
                height: 21
            }
        );

        let sb_opaque = compute_sidebar_layout_rect(exp, false);
        assert_eq!(sb_opaque.divider, None);
        assert_eq!(
            sb_opaque.tabs_row,
            Some(LayoutRect {
                x: 0,
                y: 1,
                width: 28,
                height: 1
            })
        );
        assert_eq!(
            sb_opaque.filter_row,
            Some(LayoutRect {
                x: 0,
                y: 2,
                width: 28,
                height: 1
            })
        );
        assert_eq!(
            sb_opaque.body,
            LayoutRect {
                x: 0,
                y: 3,
                width: 28,
                height: 17
            }
        );
        assert_eq!(
            sb_opaque.footer_row,
            Some(LayoutRect {
                x: 0,
                y: 21,
                width: 28,
                height: 1
            })
        );

        let sb_transparent = compute_sidebar_layout_rect(exp, true);
        assert_eq!(
            sb_transparent.divider,
            Some(LayoutRect {
                x: 27,
                y: 1,
                width: 1,
                height: 21
            })
        );
        assert_eq!(sb_transparent.body.width, 27);
        assert_eq!(
            sidebar_tab_at_col_rect(sb_opaque.tabs_row.unwrap(), 2),
            Some(SidebarKind::Workspaces)
        );
        assert_eq!(
            sidebar_tab_at_col_rect(sb_opaque.tabs_row.unwrap(), 8),
            Some(SidebarKind::Files)
        );
        assert_eq!(
            sidebar_tab_at_col_rect(sb_opaque.tabs_row.unwrap(), 14),
            Some(SidebarKind::Git)
        );
        assert_eq!(
            sidebar_tab_at_col_rect(sb_opaque.tabs_row.unwrap(), 20),
            Some(SidebarKind::Agents)
        );

        // u16::MAX y-saturation
        for transparent_bg in [false, true] {
            for h in [2u16, 3, 4, 10] {
                let hi_y = compute_sidebar_layout_rect(
                    LayoutRect {
                        x: 0,
                        y: u16::MAX,
                        width: 28,
                        height: h,
                    },
                    transparent_bg,
                );
                assert_eq!(hi_y.body.y, u16::MAX);
            }
        }

        // Pane inner layout & icon role resolution
        let pl = compute_pane_layout_with_header_rect(
            LayoutRect {
                x: 0,
                y: 1,
                width: 40,
                height: 21,
            },
            1200,
            true,
        );
        assert_eq!(
            pl.header,
            Some(LayoutRect {
                x: 0,
                y: 1,
                width: 40,
                height: 1
            })
        );
        assert_eq!(pl.gutter_digits, 4);
        assert_eq!(
            pl.gutter,
            LayoutRect {
                x: 0,
                y: 2,
                width: 7,
                height: 20
            }
        );
        assert_eq!(
            pl.text,
            LayoutRect {
                x: 7,
                y: 2,
                width: 33,
                height: 20
            }
        );

        assert_eq!(
            resolve_entry_icon(false, false, "main.rs", "nerd"),
            ("  \u{e7a8} ", IconColorRole::SyntaxNumber)
        );
        assert_eq!(
            resolve_entry_icon(true, true, "src", "ascii"),
            ("▾ ", IconColorRole::NormalAccent)
        );
    }

    struct TempDirGuard(std::path::PathBuf);

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!("{prefix}_{}_{ts}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn sync_viewport_area_and_mouse_routing_work_purely_in_vix_core() {
        let base_tmp = TempDirGuard::new("vix_core_ui_layout");
        let dir = base_tmp.path().join("alpha_repo");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("one.rs"), "hello world\nsecond line\n").unwrap();
        std::fs::write(dir.join("two.rs"), "beta gamma\ndelta\n").unwrap();

        // 1) sync_viewport_area updates viewport width/height, PTY sizes, and hover max_scroll
        let (b1, _) = Buffer::open_or_new(&dir.join("one.rs")).unwrap();
        let mut state = AppState::new_in(dir.clone(), vec![b1], &Config::default());
        state.hover_popup = Some(HoverPopupState {
            lines: (0..30).map(|i| format!("doc line {i}")).collect(),
            scroll: 0,
            max_scroll: None,
            focused: false,
            anchor_line: 0,
            anchor_col: 0,
        });
        let term_area = LayoutRect {
            x: 0,
            y: 0,
            width: 100,
            height: 24,
        };
        state.sync_viewport_area(term_area);
        assert_eq!(state.viewport.width, 95);
        assert_eq!(state.viewport.height, 21);
        assert_eq!(
            state.hover_popup.as_ref().and_then(|h| h.max_scroll),
            Some(12)
        );

        // Attach a split terminal and verify sync_viewport_area resizes the PTY
        let s_term = TerminalSession::new_headless(20, 10, "/bin/sh", BufferKind::Terminal);
        state.attach_terminal_session(s_term, Some(SplitAxis::Vertical));
        state.sync_viewport_area(term_area);
        let split_ids = state.layout.pane_ids();
        assert_eq!(split_ids.len(), 2);
        assert_eq!(
            state
                .pane_view(split_ids[1])
                .unwrap()
                .terminal
                .unwrap()
                .rows(),
            20
        );
        // Close split terminal back to single file pane on Tab 1
        state.dispatch(Command::ClosePane { force: true });
        assert_eq!(state.pane_count(), 1);
        state.sync_viewport_area(term_area);

        // 2) Clicking Row 0 Task Tab pills clears pending `d` operator before switching tabs
        state.dispatch(Command::TabNew {
            path: Some(dir.join("two.rs")),
        });
        state.dispatch(Command::Motion {
            motion: Motion::LineStart,
            count: None,
        });
        let tab2_initial = state.buffer.line_str(0).to_string();
        assert_eq!(tab2_initial, "beta gamma");

        state.dispatch(Command::SelectTabByIndex(1));
        assert_eq!(state.active_tab_index(), 1);

        let hit = compute_tabline_hit_layout_rect(
            &state,
            LayoutRect {
                x: 0,
                y: 0,
                width: 100,
                height: 1,
            },
        );
        let pill2 = hit
            .pills
            .iter()
            .copied()
            .find(|&(_, _, idx)| idx == 2)
            .expect("expected Tab 2 pill");

        let _ = state.handle_key(KeyEvent::plain(KeyCode::Char('d')));
        assert_eq!(state.key_mapper.pending_keys(), Some("d"));

        let mut drag = MouseDragState::default();
        assert!(state.route_mouse_event(
            MouseEvent {
                kind: MouseKind::Down(MouseButton::Left),
                col: pill2.0 + 1,
                row: 0,
                modifiers: Modifiers::NONE,
            },
            term_area,
            &mut drag,
        ));
        assert_eq!(state.active_tab_index(), 2);
        assert_eq!(state.mode, Mode::Normal);
        assert_eq!(state.key_mapper.pending_keys(), None);

        // Pressing `w` moves cursor forward without deleting "beta "
        let _ = state.handle_key(KeyEvent::plain(KeyCode::Char('w')));
        assert_eq!(state.buffer.line_str(0), "beta gamma");
        assert!(state.cursor.col > 0);

        // Insert mode check as well just to ensure normal editing remains intact
        state.dispatch(Command::EnterInsertMode(InsertPosition::BeforeCursor));
        state.dispatch(Command::ExitInsertMode);

        // 3) 4-column CJK `"界"` tab clips `TablineHitLayout` pill bounds to `vec![(0, 3, 1)]`
        let mut cjk_state = AppState::new(Buffer::empty(), &Config::default());
        cjk_state.icon_style = "ascii".to_string();
        cjk_state.dispatch(Command::TabRename("界".to_string()));
        let hit_cjk = compute_tabline_hit_layout_rect(
            &cjk_state,
            LayoutRect {
                x: 0,
                y: 0,
                width: 4,
                height: 1,
            },
        );
        assert_eq!(hit_cjk.pills, vec![(0, 3, 1)]);

        // 4) Vertical divider & horizontal header mouse drag resize splits cleanly (and via WorkspaceHub)
        let mut v_state = AppState::new(Buffer::empty(), &Config::default());
        let mut p1 = TerminalSession::new_headless(80, 21, "pty-1", BufferKind::Terminal);
        p1.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h");
        v_state.attach_terminal_session(p1, None);
        let mut p2 = TerminalSession::new_headless(39, 20, "pty-2", BufferKind::Terminal);
        p2.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h");
        v_state.attach_terminal_session(p2, Some(SplitAxis::Vertical));

        let area_80x24 = LayoutRect {
            x: 0,
            y: 0,
            width: 80,
            height: 24,
        };
        let ws_80x21 = LayoutRect {
            x: 0,
            y: 1,
            width: 80,
            height: 21,
        };
        let mut hub = WorkspaceHub::from_single(v_state);
        hub.sync_viewport_area(area_80x24);
        assert_eq!(hub.active().effective_dividers(ws_80x21)[0].1.x, 40);

        let mut v_drag = MouseDragState::default();
        assert!(!hub.route_mouse_event(
            MouseEvent {
                kind: MouseKind::Down(MouseButton::Left),
                col: 40,
                row: 10,
                modifiers: Modifiers::NONE,
            },
            area_80x24,
            &mut v_drag,
        ));
        assert!(hub.route_mouse_event(
            MouseEvent {
                kind: MouseKind::Drag(MouseButton::Left),
                col: 55,
                row: 10,
                modifiers: Modifiers::NONE,
            },
            area_80x24,
            &mut v_drag,
        ));
        assert!(!hub.route_mouse_event(
            MouseEvent {
                kind: MouseKind::Up(MouseButton::Left),
                col: 55,
                row: 10,
                modifiers: Modifiers::NONE,
            },
            area_80x24,
            &mut v_drag,
        ));
        let v_rects = hub.active().effective_pane_rects(ws_80x21);
        assert_eq!(v_rects[0].1.width, 55);
        assert_eq!(v_rects[1].1.width, 24);

        // Horizontal split header drag
        let mut h_state = AppState::new(Buffer::from_text("top\n", None), &Config::default());
        h_state.dispatch(Command::SplitPane {
            axis: SplitAxis::Horizontal,
            path: None,
        });
        let h_ids = h_state.layout.pane_ids();
        h_state.focus_pane(h_ids[0]);
        h_state.sync_viewport_area(area_80x24);
        let before_h = h_state.effective_pane_rects(ws_80x21);
        let bottom_hdr_y = before_h[1].1.y;
        let mut h_drag = MouseDragState::default();
        let _ = h_state.route_mouse_event(
            MouseEvent {
                kind: MouseKind::Down(MouseButton::Left),
                col: 15,
                row: bottom_hdr_y,
                modifiers: Modifiers::NONE,
            },
            area_80x24,
            &mut h_drag,
        );
        assert!(h_state.route_mouse_event(
            MouseEvent {
                kind: MouseKind::Drag(MouseButton::Left),
                col: 15,
                row: bottom_hdr_y - 4,
                modifiers: Modifiers::NONE,
            },
            area_80x24,
            &mut h_drag,
        ));
        let _ = h_state.route_mouse_event(
            MouseEvent {
                kind: MouseKind::Up(MouseButton::Left),
                col: 15,
                row: bottom_hdr_y - 4,
                modifiers: Modifiers::NONE,
            },
            area_80x24,
            &mut h_drag,
        );
        let after_h = h_state.effective_pane_rects(ws_80x21);
        assert_eq!(after_h[1].1.height, before_h[1].1.height + 4);
    }
}
