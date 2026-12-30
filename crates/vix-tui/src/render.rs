use crate::layout::{
    PaneInnerLayout, SIDEBAR_TAB_LEADING, SIDEBAR_TAB_SEP, SIDEBAR_TABS, SidebarLayout,
    WorkspaceAreas, from_layout_rect, to_layout_rect,
};
#[cfg(test)]
use crate::layout::{compute_pane_layout, compute_sidebar_layout, compute_workspace_areas_full};
use crate::theme::Theme;
use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use vix_core::{
    AgentsPromptModalFrame, AgentsSidebarRowFrame, AppState, CommandBarFrame, EditorPaneFrame,
    ExplorerPromptModalFrame, GitDiffFrame, GitDiffRowKindFrame, GitPromptModalFrame,
    GitSidebarBodyFrame, GitStatusRowFrame, GlobalSearchBadgeKind, GlobalSearchModalFrame,
    HoverPopupFrame, LspPickerModalFrame, MessageKind, Mode, PaneContentFrame, PaneHeaderFrame,
    PickerModalFrame, SidebarBodyFrame, SidebarFrame, SidebarSubHeaderFrame, StatusBarFrame,
    TablineBg, TablineFg, TablineHitLayout, TablinePlan, TablineStyle, TermCommentPopupFrame,
    TerminalPaneFrame, UiFrame, WorkspaceBodyFrame, WorkspacesPromptModalFrame,
    WorkspacesSidebarRowFrame, compute_tabline_hit_layout_rect, iter_display_clusters,
    sanitize_single_line, tail_window_to_width, truncate_styled_segments, truncate_to_width,
    wrap_input_with_cursor,
};

/// Truncate a sequence of styled spans to `max_w` display columns, preserving styles and never
/// splitting multi-byte UTF-8 characters, CJK wide chars, combining marks, or ZWJ emoji.
fn truncate_spans_to_width(spans: Vec<Span<'static>>, max_w: usize) -> Vec<Span<'static>> {
    let segs = spans
        .into_iter()
        .map(|sp| (sp.content.into_owned(), sp.style))
        .collect();
    truncate_styled_segments(segs, max_w, Style::default())
        .into_iter()
        .map(|(txt, style)| Span::styled(txt, style))
        .collect()
}

/// Push `text` onto `out` truncated to `max_w` display columns, highlighting any cluster whose
/// byte range overlaps `match_range` without ever slicing on arbitrary byte indices.
///
/// When `text` exceeds `max_w` and the highlighted match would be clipped off the right edge,
/// this shifts the display-cluster window right (prepending `…` and keeping prefix context before
/// the match) so the highlighted match remains visible in both hit-list rows and preview lines.
fn push_highlighted_truncated_spans(
    out: &mut Vec<Span<'static>>,
    text: &str,
    match_range: Option<(usize, usize)>,
    max_w: usize,
    normal_style: Style,
    highlight_style: Style,
) {
    if max_w == 0 || text.is_empty() {
        return;
    }
    let visible: Vec<(usize, usize, usize, &str)> = iter_display_clusters(text)
        .into_iter()
        .filter(|&(_, _, w, cluster)| !(w == 0 && cluster.chars().all(char::is_control)))
        .collect();
    if visible.is_empty() {
        return;
    }

    let total_w: usize = visible.iter().map(|&(_, _, w, _)| w).sum();
    if total_w > max_w && max_w == 1 {
        out.push(Span::styled("…".to_string(), normal_style));
        return;
    }

    // Locate the first and last visible clusters overlapping `match_range`.
    let mut match_first_idx: Option<usize> = None;
    let mut match_last_idx: Option<usize> = None;
    let mut col_before_first = 0usize;
    let mut col_after_last = 0usize;
    if let Some((ms, me)) = match_range
        && ms < me
    {
        let mut acc_col = 0usize;
        for (idx, &(start, end, w, _)) in visible.iter().enumerate() {
            if start < me && end > ms {
                if match_first_idx.is_none() {
                    match_first_idx = Some(idx);
                    col_before_first = acc_col;
                }
                match_last_idx = Some(idx);
                col_after_last = acc_col + w;
            }
            acc_col += w;
        }
    }

    // Determine starting cluster index: anchor from 0 unless the match would be clipped off.
    let start_idx = if total_w <= max_w {
        0
    } else if let (Some(first_idx), Some(_)) = (match_first_idx, match_last_idx)
        && col_after_last > max_w.saturating_sub(1)
    {
        let inner_budget = max_w.saturating_sub(1); // reserve 1 col for leading `…`
        let match_w = col_after_last.saturating_sub(col_before_first);
        let suffix_w = total_w.saturating_sub(col_before_first);
        // Reserve 1 column for trailing `…` when trailing text after the match will still clip.
        let match_budget = if suffix_w > inner_budget {
            inner_budget.saturating_sub(1)
        } else {
            inner_budget
        };
        let desired_prefix =
            (max_w / 3).min(match_budget.saturating_sub(match_w.min(match_budget)));
        let max_prefix = desired_prefix.max(inner_budget.saturating_sub(suffix_w));

        let mut idx = first_idx;
        let mut prefix_w = 0usize;
        while idx > 0 {
            let prev_w = visible[idx - 1].2;
            if prefix_w + prev_w > max_prefix {
                break;
            }
            prefix_w += prev_w;
            idx -= 1;
        }
        idx
    } else {
        0
    };

    let leading_ellipsis = start_idx > 0;
    let avail_after_lead = max_w.saturating_sub(usize::from(leading_ellipsis));
    let rem_w: usize = visible[start_idx..].iter().map(|&(_, _, w, _)| w).sum();
    let mut trailing_ellipsis = rem_w > avail_after_lead;
    let mut content_limit = if trailing_ellipsis {
        avail_after_lead.saturating_sub(1)
    } else {
        avail_after_lead
    };

    // On tiny widths (e.g. max_w == 2 with a 2-col matching wide char at start_idx, or max_w == 3
    // with leading `…` + a 2-col wide char), if reserving trailing `…` leaves zero room for the
    // first cluster (which itself fits in `avail_after_lead`), prefer showing the cluster over an
    // empty `…` / `……`.
    if trailing_ellipsis
        && let Some(&(first_s, first_e, first_w, _)) = visible.get(start_idx)
        && first_w > content_limit
        && first_w <= avail_after_lead
        && (leading_ellipsis
            || match_range.is_some_and(|(ms, me)| ms < me && first_s < me && first_e > ms))
    {
        trailing_ellipsis = false;
        content_limit = avail_after_lead;
    }

    if leading_ellipsis {
        out.push(Span::styled("…".to_string(), normal_style));
    }

    let mut used_w = 0usize;
    let mut cur_buf = String::new();
    let mut cur_hl: Option<bool> = None;

    for &(start, end, w, cluster) in &visible[start_idx..] {
        if used_w + w > content_limit {
            break;
        }
        used_w += w;
        let is_hl = match_range.is_some_and(|(ms, me)| ms < me && start < me && end > ms);
        if cur_hl != Some(is_hl) {
            if !cur_buf.is_empty() {
                let st = if cur_hl == Some(true) {
                    highlight_style
                } else {
                    normal_style
                };
                out.push(Span::styled(std::mem::take(&mut cur_buf), st));
            }
            cur_hl = Some(is_hl);
        }
        if cluster == "\t" {
            cur_buf.push(' ');
        } else {
            cur_buf.push_str(cluster);
        }
    }

    if !cur_buf.is_empty() {
        let st = if cur_hl == Some(true) {
            highlight_style
        } else {
            normal_style
        };
        out.push(Span::styled(cur_buf, st));
    }
    if trailing_ellipsis {
        out.push(Span::styled("…".to_string(), normal_style));
    }
}

fn fill_rect(buf: &mut ratatui::buffer::Buffer, rect: Rect, style: Style) {
    let x_end = rect.right().min(buf.area.right());
    let y_end = rect.bottom().min(buf.area.bottom());
    let x_start = rect.x.max(buf.area.x);
    let y_start = rect.y.max(buf.area.y);
    for y in y_start..y_end {
        for x in x_start..x_end {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.reset();
                cell.set_symbol(" ");
                cell.set_style(style);
            }
        }
    }
}

fn build_two_tone_hint_spans(
    hints: &[(&str, &str)],
    bg: ratatui::style::Color,
    theme: &Theme,
    max_w: usize,
) -> Vec<Span<'static>> {
    if max_w == 0 || hints.is_empty() {
        return Vec::new();
    }
    let key_style = Style::default().fg(theme.fg_secondary).bg(bg);
    let desc_style = Style::default().fg(theme.fg_muted).bg(bg);
    let mut spans = Vec::with_capacity(1 + hints.len() * 3);
    spans.push(Span::styled("  ".to_string(), desc_style));
    for (idx, (key, desc)) in hints.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::styled("   ".to_string(), desc_style));
        }
        spans.push(Span::styled((*key).to_string(), key_style));
        spans.push(Span::styled(format!(" {desc}"), desc_style));
    }
    truncate_spans_to_width(spans, max_w)
}

fn dim_backdrop(buf: &mut ratatui::buffer::Buffer, area: Rect, theme: &Theme) {
    let x_end = area.right().min(buf.area.right());
    let y_end = area.bottom().min(buf.area.bottom());
    let x_start = area.x.max(buf.area.x);
    let y_start = area.y.max(buf.area.y);
    let apply_crust = theme.bg_crust != ratatui::style::Color::Reset;
    for y in y_start..y_end {
        for x in x_start..x_end {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.modifier.insert(Modifier::DIM);
                if apply_crust {
                    cell.set_bg(theme.bg_crust);
                }
            }
        }
    }
}

fn build_modal_footer_spans(
    hints: &[(&str, &str)],
    bg: ratatui::style::Color,
    theme: &Theme,
    max_w: usize,
) -> Vec<Span<'static>> {
    if max_w == 0 || hints.is_empty() {
        return Vec::new();
    }
    let key_style = Style::default().fg(theme.fg_secondary).bg(bg);
    let desc_style = Style::default().fg(theme.fg_muted).bg(bg);
    let mut spans = Vec::with_capacity(hints.len() * 3);
    for (idx, (key, desc)) in hints.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::styled("   ".to_string(), desc_style));
        }
        spans.push(Span::styled((*key).to_string(), key_style));
        spans.push(Span::styled(format!(" {desc}"), desc_style));
    }
    truncate_spans_to_width(spans, max_w)
}

fn render_modal_header(
    frame: &mut Frame<'_>,
    row_rect: Rect,
    left_spans: Vec<Span<'static>>,
    right_hint: &str,
    bg: ratatui::style::Color,
    theme: &Theme,
) {
    if row_rect.width == 0 || row_rect.height == 0 {
        return;
    }
    let right_w = unicode_width::UnicodeWidthStr::width(right_hint);
    let show_right = !right_hint.is_empty() && (row_rect.width as usize) >= right_w + 8;
    let left_budget = if show_right {
        (row_rect.width as usize).saturating_sub(right_w + 1)
    } else {
        row_rect.width as usize
    };
    let clipped_left = truncate_spans_to_width(left_spans, left_budget);
    frame.render_widget(
        Paragraph::new(Line::from(clipped_left)),
        Rect::new(row_rect.x, row_rect.y, left_budget as u16, 1),
    );
    if show_right {
        let rx = row_rect.right().saturating_sub(right_w as u16);
        frame.render_widget(
            Paragraph::new(Span::styled(
                right_hint.to_string(),
                Style::default().fg(theme.fg_muted).bg(bg),
            )),
            Rect::new(rx, row_rect.y, right_w as u16, 1),
        );
    }
}

fn render_pane_header(
    frame: &mut Frame<'_>,
    hdr: &PaneHeaderFrame,
    fallback_mode: Mode,
    theme: &Theme,
) {
    let hdr_rect = from_layout_rect(hdr.rect);
    if hdr_rect.width == 0 || hdr_rect.height == 0 {
        return;
    }
    let is_active = hdr.is_active;
    let mode = hdr.accent_mode.unwrap_or(fallback_mode);
    let hdr_bg = if is_active {
        theme.bg_surface0
    } else {
        theme.bg_mantle
    };
    fill_rect(
        frame.buffer_mut(),
        hdr_rect,
        Style::default().bg(hdr_bg).fg(theme.fg_muted),
    );

    let bar_style = if is_active {
        Style::default()
            .fg(theme.mode_accent(mode))
            .bg(hdr_bg)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(theme.fg_muted).bg(hdr_bg)
    };
    let mut title_style = if is_active {
        Style::default()
            .fg(theme.fg_primary)
            .bg(hdr_bg)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(theme.fg_muted).bg(hdr_bg)
    };
    if hdr.is_preview {
        title_style = title_style.add_modifier(Modifier::ITALIC);
    }
    let right_style = Style::default().fg(theme.fg_muted).bg(hdr_bg);

    let total_w = hdr_rect.width as usize;
    let right_full = if hdr.right_label.is_empty() {
        String::new()
    } else {
        format!("{}  ", hdr.right_label)
    };
    let right_w = unicode_width::UnicodeWidthStr::width(right_full.as_str());
    let show_right = !right_full.is_empty() && total_w > right_w + 8;
    let left_budget = if show_right {
        total_w.saturating_sub(right_w + 1)
    } else {
        total_w
    };

    let mut left_spans = vec![
        Span::styled(if is_active { "▎ " } else { "  " }.to_string(), bar_style),
        Span::styled(hdr.left_label.clone(), title_style),
    ];
    if let Some(ref dirty) = hdr.dirty_suffix {
        left_spans.push(Span::styled(
            dirty.clone(),
            Style::default()
                .fg(theme.command_accent)
                .bg(hdr_bg)
                .add_modifier(Modifier::BOLD),
        ));
    }
    let left_truncated = truncate_spans_to_width(left_spans, left_budget);
    frame.render_widget(
        Paragraph::new(Line::from(left_truncated)),
        Rect::new(hdr_rect.x, hdr_rect.y, left_budget as u16, 1),
    );

    if show_right {
        let rx = hdr_rect.right().saturating_sub(right_w as u16);
        frame.render_widget(
            Paragraph::new(Span::styled(right_full, right_style)),
            Rect::new(rx, hdr_rect.y, right_w as u16, 1),
        );
    }
}

fn map_term_color(c: vix_core::TermColor) -> ratatui::style::Color {
    use ratatui::style::Color;
    use vix_core::TermColor;
    match c {
        TermColor::Default => Color::Reset,
        TermColor::Named(idx) => match idx {
            0 => Color::Black,
            1 => Color::Red,
            2 => Color::Green,
            3 => Color::Yellow,
            4 => Color::Blue,
            5 => Color::Magenta,
            6 => Color::Cyan,
            7 => Color::Gray,
            8 => Color::DarkGray,
            9 => Color::LightRed,
            10 => Color::LightGreen,
            11 => Color::LightYellow,
            12 => Color::LightBlue,
            13 => Color::LightMagenta,
            14 => Color::LightCyan,
            15 => Color::White,
            other => Color::Indexed(other),
        },
        TermColor::Indexed(idx) => Color::Indexed(idx),
        TermColor::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

fn render_terminal_pane(
    frame: &mut Frame<'_>,
    term: &TerminalPaneFrame,
    ui_mode: Mode,
    theme: &Theme,
) {
    if let Some(ref hdr) = term.header {
        render_pane_header(frame, hdr, ui_mode, theme);
    }
    let inner = from_layout_rect(term.inner.content);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let snap = &term.snapshot;
    let show_vi_cursor = term.show_vi_cursor;
    let viewport_h = inner.height as usize;
    let max_w = inner.width as usize;

    let mut screen_y = 0usize;
    for (row_idx, row_cells) in snap.cells.iter().enumerate() {
        if screen_y >= viewport_h {
            break;
        }
        let y = inner.y + screen_y as u16;
        {
            let buf = frame.buffer_mut();
            for col_idx in 0..max_w {
                let Some(tcell) = row_cells.get(col_idx) else {
                    break;
                };
                if tcell.wide_spacer {
                    continue;
                }
                let mut combined_sym = None;
                let sym_width =
                    if let Some(zw) = tcell.zerowidth.as_deref().filter(|z| !z.is_empty()) {
                        let mut sym = String::with_capacity(tcell.ch.len_utf8() + zw.len() * 4);
                        sym.push(tcell.ch);
                        for &extra in zw {
                            sym.push(extra);
                        }
                        let w = unicode_width::UnicodeWidthStr::width(sym.as_str());
                        combined_sym = Some(sym);
                        w
                    } else {
                        unicode_width::UnicodeWidthChar::width(tcell.ch).unwrap_or(1)
                    };
                let clip_wide = sym_width > 1 && col_idx + sym_width > max_w;

                let fg_color = match tcell.fg {
                    vix_core::TermColor::Default => theme.fg_primary,
                    other => map_term_color(other),
                };
                let bg_color = match tcell.bg {
                    vix_core::TermColor::Default => theme.bg_base,
                    other => map_term_color(other),
                };
                let mut style = Style::default().fg(fg_color).bg(bg_color);
                if tcell.bold {
                    style = style.add_modifier(Modifier::BOLD);
                }
                if tcell.italic {
                    style = style.add_modifier(Modifier::ITALIC);
                }
                if tcell.underline {
                    style = style.add_modifier(Modifier::UNDERLINED);
                }
                if tcell.dim {
                    style = style.add_modifier(Modifier::DIM);
                }
                if tcell.inverse {
                    style = style.add_modifier(Modifier::REVERSED);
                }
                if tcell.selected {
                    style = style.bg(theme.selection_bg);
                } else if tcell.search_match {
                    style = style
                        .bg(theme.search_current_bg)
                        .fg(theme.search_current_fg);
                }
                if show_vi_cursor && snap.vi_cursor == Some((row_idx, col_idx)) {
                    style = style.add_modifier(Modifier::REVERSED);
                }

                let x = inner.x + col_idx as u16;
                if let Some(cell) = buf.cell_mut((x, y)) {
                    if clip_wide {
                        cell.set_symbol(" ");
                    } else if let Some(sym) = combined_sym.as_deref() {
                        cell.set_symbol(sym);
                    } else {
                        let mut utf8 = [0u8; 4];
                        cell.set_symbol(tcell.ch.encode_utf8(&mut utf8));
                    }
                    cell.set_style(style);
                }
            }
        }
        screen_y += 1;

        for strip in term.comment_strips.iter().filter(|s| s.vis_row == row_idx) {
            let (bg, fg) = if strip.resolved {
                (theme.comment_resolved_bg, theme.comment_resolved_fg)
            } else {
                (theme.comment_open_bg, theme.comment_open_fg)
            };
            let strip_style = Style::default().bg(bg).fg(fg);
            for line_text in &strip.wrapped_lines {
                if screen_y >= viewport_h {
                    break;
                }
                let strip_rect = Rect::new(inner.x, inner.y + screen_y as u16, inner.width, 1);
                frame.render_widget(
                    Paragraph::new(Span::styled(line_text.as_str(), strip_style)),
                    strip_rect,
                );
                screen_y += 1;
            }
        }
    }
}

fn render_term_comment_popup(
    frame: &mut Frame<'_>,
    area: Rect,
    popup: &TermCommentPopupFrame,
    theme: &Theme,
) {
    if area.width < 10 || area.height < 5 {
        return;
    }

    let popup_width = 76u16
        .min(area.width.saturating_sub(4))
        .max(area.width.min(10));
    let popup_height = 9u16
        .min(area.height.saturating_sub(2))
        .max(area.height.min(5));
    if popup_width < 4 || popup_height < 3 {
        return;
    }
    let popup_x = area.x + (area.width.saturating_sub(popup_width)) / 2;
    let popup_y = area.y + (area.height.saturating_sub(popup_height)) / 2;
    let popup_rect = Rect::new(popup_x, popup_y, popup_width, popup_height);

    dim_backdrop(frame.buffer_mut(), area, theme);
    frame.render_widget(ratatui::widgets::Clear, popup_rect);
    fill_rect(
        frame.buffer_mut(),
        popup_rect,
        Style::default().bg(theme.bg_elevated).fg(theme.fg_primary),
    );

    let pad_x = if popup_rect.width >= 24 {
        2u16
    } else if popup_rect.width >= 10 {
        1u16
    } else {
        0u16
    };
    let pad_y = u16::from(popup_rect.height >= 7);
    let content_x = popup_rect.x + pad_x;
    let content_w = popup_rect.width.saturating_sub(pad_x * 2);
    let content_y = popup_rect.y + pad_y;
    let content_h = popup_rect.height.saturating_sub(pad_y * 2);
    if content_w == 0 || content_h == 0 {
        return;
    }

    render_modal_header(
        frame,
        Rect::new(content_x, content_y, content_w, 1),
        vec![Span::styled(
            popup.title.clone(),
            Style::default()
                .fg(theme.fg_primary)
                .bg(theme.bg_elevated)
                .add_modifier(Modifier::BOLD),
        )],
        "esc",
        theme.bg_elevated,
        theme,
    );

    let has_footer = content_h >= 3;
    let footer_y = content_y + content_h - 1;
    let input_y = content_y + 1;
    let input_h = if has_footer {
        content_h.saturating_sub(2)
    } else {
        content_h.saturating_sub(1)
    };

    if input_h > 0 {
        let input_box = Rect::new(content_x, input_y, content_w, input_h);
        fill_rect(
            frame.buffer_mut(),
            input_box,
            Style::default().bg(theme.bg_surface0).fg(theme.fg_primary),
        );
        let in_pad = u16::from(input_box.width >= 12);
        let text_rect = Rect::new(
            input_box.x + in_pad,
            input_box.y,
            input_box.width.saturating_sub(in_pad * 2),
            input_box.height,
        );
        if text_rect.width > 0 {
            let (wrapped_lines, _, cy) = wrap_input_with_cursor(
                &popup.input,
                popup.cursor_display_width,
                text_rect.width as usize,
            );
            let vis_rows = text_rect.height as usize;
            let scroll_y = if cy >= vis_rows { cy + 1 - vis_rows } else { 0 };
            let display_lines: Vec<Line> = wrapped_lines
                .iter()
                .skip(scroll_y)
                .take(vis_rows)
                .map(|s| {
                    Line::from(Span::styled(
                        s.as_str(),
                        Style::default().fg(theme.fg_primary).bg(theme.bg_surface0),
                    ))
                })
                .collect();
            frame.render_widget(Paragraph::new(display_lines), text_rect);
        }
    }

    if has_footer {
        let hints: &[(&str, &str)] = if popup.is_edit {
            &[
                ("↵", "save"),
                ("ctrl+s", "paste to PTY"),
                ("ctrl+r", "resolve"),
                ("ctrl+d", "del"),
                ("esc", "cancel"),
            ]
        } else {
            &[("↵", "save"), ("ctrl+s", "paste to PTY"), ("esc", "cancel")]
        };
        let footer_spans =
            build_modal_footer_spans(hints, theme.bg_elevated, theme, content_w as usize);
        frame.render_widget(
            Paragraph::new(Line::from(footer_spans)),
            Rect::new(content_x, footer_y, content_w, 1),
        );
    }
}

fn render_agents_sidebar_body(
    frame: &mut Frame<'_>,
    body_rect: Rect,
    focused: bool,
    empty: bool,
    rows: &[AgentsSidebarRowFrame],
    icon_style: &str,
    theme: &Theme,
) {
    use vix_core::{AgentState, AttentionKind};

    if body_rect.width == 0 || body_rect.height == 0 {
        return;
    }

    let max_w = body_rect.width as usize;

    if empty {
        let empty_lines = vec![Line::from(Span::styled(
            truncate_to_width("  no active sessions", max_w),
            Style::default().fg(theme.fg_muted).bg(theme.bg_mantle),
        ))];
        frame.render_widget(Paragraph::new(empty_lines), body_rect);
        return;
    }

    let vis_h = body_rect.height as usize;
    let mut lines: Vec<Line<'static>> = Vec::with_capacity(rows.len().min(vis_h));

    for row in rows.iter().take(vis_h) {
        match row {
            AgentsSidebarRowFrame::SectionHeader(section_label) => {
                let hdr = truncate_to_width(section_label, max_w);
                lines.push(Line::from(Span::styled(
                    hdr,
                    Style::default().fg(theme.fg_muted).bg(theme.bg_mantle),
                )));
            }
            AgentsSidebarRowFrame::Session {
                title,
                status,
                attention_kind,
                progress,
                needs_attention,
                exited,
                resumable,
                workspace_tag,
                is_selected,
            } => {
                let is_selected = *is_selected;
                let row_bg = if is_selected {
                    theme.bg_surface0
                } else {
                    theme.bg_mantle
                };
                let mut row_style = Style::default().bg(row_bg).fg(if is_selected {
                    theme.fg_primary
                } else {
                    theme.fg_secondary
                });
                if is_selected && focused {
                    row_style = row_style.add_modifier(Modifier::BOLD);
                }

                let bar_glyph = if is_selected { "▎ " } else { "  " };
                let bar_fg = if is_selected && focused {
                    theme.border_focus
                } else {
                    theme.fg_muted
                };

                let (icon, icon_color, mut badge, mut badge_color) = match status {
                    AgentState::Blocked => {
                        let kind_badge = match attention_kind {
                            Some(AttentionKind::Permission) => "[perm]".to_string(),
                            Some(AttentionKind::Question) => "[ask]".to_string(),
                            Some(AttentionKind::Auth) => "[auth]".to_string(),
                            Some(AttentionKind::Notification) | None => "[blocked]".to_string(),
                        };
                        let glyph = if icon_style == "ascii" { "!" } else { "•" };
                        (
                            glyph,
                            theme.command_accent,
                            kind_badge,
                            theme.command_accent,
                        )
                    }
                    AgentState::Error => ("✖", theme.error_fg, "[err]".to_string(), theme.error_fg),
                    AgentState::Working => {
                        let pct_badge = progress.map(|p| format!("{p}%")).unwrap_or_default();
                        ("◐", theme.terminal_accent, pct_badge, theme.terminal_accent)
                    }
                    AgentState::Done => ("✓", theme.diff_add_fg, String::new(), theme.diff_add_fg),
                    AgentState::Idle => {
                        if *needs_attention {
                            let glyph = if icon_style == "ascii" { "*" } else { "•" };
                            (
                                glyph,
                                theme.command_accent,
                                "[attn]".to_string(),
                                theme.command_accent,
                            )
                        } else {
                            ("○", theme.fg_muted, String::new(), theme.fg_muted)
                        }
                    }
                };

                if let Some(code) = exited {
                    badge = if *resumable {
                        format!("[exit {code} ↻]")
                    } else {
                        format!("[exit {code}]")
                    };
                    badge_color = if *resumable {
                        theme.terminal_accent
                    } else {
                        theme.fg_muted
                    };
                }

                let prefix = format!("{bar_glyph}{icon} ");
                let prefix_w = unicode_width::UnicodeWidthStr::width(prefix.as_str());
                let badge_part = match (badge.is_empty(), workspace_tag.as_deref()) {
                    (true, None) => String::new(),
                    (false, None) => format!(" {badge}"),
                    (true, Some(ws)) => format!(" {ws}"),
                    (false, Some(ws)) => format!(" {badge} {ws}"),
                };
                let badge_w = unicode_width::UnicodeWidthStr::width(badge_part.as_str());

                let mut spans = vec![
                    Span::styled(
                        bar_glyph.to_string(),
                        Style::default().fg(bar_fg).bg(row_bg),
                    ),
                    Span::styled(
                        icon.to_string(),
                        Style::default()
                            .fg(icon_color)
                            .bg(row_bg)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(" ".to_string(), row_style),
                ];

                if max_w > prefix_w {
                    let avail = max_w - prefix_w;
                    if !badge_part.is_empty() && avail > badge_w + 1 {
                        let title_budget = avail - badge_w;
                        let display_title = truncate_to_width(title, title_budget);
                        let title_w = unicode_width::UnicodeWidthStr::width(display_title.as_str());
                        let pad = " ".repeat(title_budget.saturating_sub(title_w));
                        let title_style = if exited.is_some() {
                            Style::default()
                                .fg(theme.fg_muted)
                                .bg(row_bg)
                                .add_modifier(Modifier::DIM)
                        } else {
                            row_style
                        };
                        spans.push(Span::styled(format!("{display_title}{pad}"), title_style));
                        let mut b_style = Style::default().fg(badge_color).bg(row_bg);
                        if exited.is_some() {
                            b_style = b_style.add_modifier(Modifier::DIM);
                        }
                        spans.push(Span::styled(badge_part, b_style));
                    } else {
                        let combined = format!("{title}{badge_part}");
                        let display = truncate_to_width(&combined, avail);
                        let disp_w = unicode_width::UnicodeWidthStr::width(display.as_str());
                        let pad = " ".repeat(avail.saturating_sub(disp_w));
                        spans.push(Span::styled(format!("{display}{pad}"), row_style));
                    }
                }

                lines.push(Line::from(truncate_spans_to_width(spans, max_w)));
            }
            AgentsSidebarRowFrame::Subtitle { text, is_selected } => {
                let is_selected = *is_selected;
                let row_bg = if is_selected {
                    theme.bg_surface0
                } else {
                    theme.bg_mantle
                };
                let bar_fg = if is_selected && focused {
                    theme.border_focus
                } else {
                    theme.fg_muted
                };
                let sub_prefix = if is_selected { "▎   " } else { "    " };
                let sub_prefix_w = unicode_width::UnicodeWidthStr::width(sub_prefix);
                if max_w > sub_prefix_w {
                    let preview_budget = max_w - sub_prefix_w;
                    let preview = truncate_to_width(text, preview_budget);
                    let preview_w = unicode_width::UnicodeWidthStr::width(preview.as_str());
                    let pad = " ".repeat(preview_budget.saturating_sub(preview_w));
                    lines.push(Line::from(vec![
                        Span::styled(
                            sub_prefix.to_string(),
                            Style::default().fg(bar_fg).bg(row_bg),
                        ),
                        Span::styled(
                            format!("{preview}{pad}"),
                            Style::default().fg(theme.fg_muted).bg(row_bg),
                        ),
                    ]));
                }
            }
        }
    }

    frame.render_widget(Paragraph::new(lines), body_rect);
}

fn render_agents_prompt(
    frame: &mut Frame<'_>,
    area: Rect,
    prompt: &AgentsPromptModalFrame,
    theme: &Theme,
) {
    if area.width < 10 || area.height < 5 {
        return;
    }

    let popup_width = 52u16
        .min(area.width.saturating_sub(4))
        .max(area.width.min(10));
    let popup_height = 6u16
        .min(area.height.saturating_sub(2))
        .max(5u16.min(area.height));
    let popup_x = area.x + (area.width.saturating_sub(popup_width)) / 2;
    let popup_y = area.y + (area.height.saturating_sub(popup_height)) / 2;
    let popup_rect = Rect::new(popup_x, popup_y, popup_width, popup_height);

    dim_backdrop(frame.buffer_mut(), area, theme);
    frame.render_widget(ratatui::widgets::Clear, popup_rect);
    fill_rect(
        frame.buffer_mut(),
        popup_rect,
        Style::default().bg(theme.bg_elevated).fg(theme.fg_primary),
    );

    let pad_x = if popup_rect.width >= 20 { 2u16 } else { 1u16 };
    let pad_y = u16::from(popup_rect.height >= 6);
    let cx = popup_rect.x + pad_x;
    let cw = popup_rect.width.saturating_sub(pad_x * 2);
    let cy = popup_rect.y + pad_y;
    let ch = popup_rect.height.saturating_sub(pad_y * 2);
    if cw == 0 || ch == 0 {
        return;
    }

    let (title_text, title_fg, hints): (&str, ratatui::style::Color, &[(&str, &str)]) = match prompt
    {
        AgentsPromptModalFrame::NewAgent { .. } => (
            "New Agent Session",
            theme.fg_primary,
            &[("↵", "run"), ("esc", "cancel")],
        ),
        AgentsPromptModalFrame::Rename { .. } => (
            "Rename Session",
            theme.fg_primary,
            &[("↵", "rename"), ("esc", "cancel")],
        ),
        AgentsPromptModalFrame::ConfirmKill { .. } => (
            "Confirm Kill Session",
            theme.error_fg,
            &[("y", "kill"), ("n/esc", "cancel")],
        ),
    };

    render_modal_header(
        frame,
        Rect::new(cx, cy, cw, 1),
        vec![Span::styled(
            title_text.to_string(),
            Style::default()
                .fg(title_fg)
                .bg(theme.bg_elevated)
                .add_modifier(Modifier::BOLD),
        )],
        "esc",
        theme.bg_elevated,
        theme,
    );

    if ch >= 2 {
        let input_row_y = cy + 1;
        match prompt {
            AgentsPromptModalFrame::NewAgent { window_text, .. }
            | AgentsPromptModalFrame::Rename { window_text, .. } => {
                let input_rect = Rect::new(cx, input_row_y, cw, 1);
                fill_rect(
                    frame.buffer_mut(),
                    input_rect,
                    Style::default().bg(theme.bg_surface0).fg(theme.fg_primary),
                );
                let prefix = if cw >= 8 { "  > " } else { "> " };
                frame.render_widget(
                    Paragraph::new(Line::from(vec![
                        Span::styled(
                            prefix.to_string(),
                            Style::default()
                                .fg(theme.agents_accent)
                                .bg(theme.bg_surface0)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            window_text.clone(),
                            Style::default().fg(theme.fg_primary).bg(theme.bg_surface0),
                        ),
                    ])),
                    input_rect,
                );
            }
            AgentsPromptModalFrame::ConfirmKill { title } => {
                let msg = truncate_to_width(&format!("Terminate '{title}'?"), cw as usize);
                frame.render_widget(
                    Paragraph::new(Span::styled(
                        msg,
                        Style::default().fg(theme.fg_primary).bg(theme.bg_elevated),
                    )),
                    Rect::new(cx, input_row_y, cw, 1),
                );
            }
        }
    }

    if ch >= 3 {
        let footer_y = cy + ch - 1;
        let spans = build_modal_footer_spans(hints, theme.bg_elevated, theme, cw as usize);
        frame.render_widget(
            Paragraph::new(Line::from(spans)),
            Rect::new(cx, footer_y, cw, 1),
        );
    }
}

fn render_workspaces_sidebar_body(
    frame: &mut Frame<'_>,
    body_rect: Rect,
    focused: bool,
    empty: bool,
    rows: &[WorkspacesSidebarRowFrame],
    icon_style: &str,
    theme: &Theme,
) {
    if body_rect.width == 0 || body_rect.height == 0 {
        return;
    }
    let max_w = body_rect.width as usize;
    if empty {
        let empty_lines = vec![Line::from(Span::styled(
            truncate_to_width("  no workspaces", max_w),
            Style::default().fg(theme.fg_muted).bg(theme.bg_mantle),
        ))];
        frame.render_widget(Paragraph::new(empty_lines), body_rect);
        return;
    }

    let vis_h = body_rect.height as usize;
    let mut lines: Vec<Line<'static>> = Vec::with_capacity(rows.len().min(vis_h));

    for item in rows.iter().take(vis_h) {
        match item {
            WorkspacesSidebarRowFrame::SectionHeader(label) => {
                let text = format!("  {}", label.to_lowercase());
                lines.push(Line::from(Span::styled(
                    truncate_to_width(&text, max_w),
                    Style::default().fg(theme.fg_muted).bg(theme.bg_mantle),
                )));
            }
            WorkspacesSidebarRowFrame::Workspace {
                name,
                branch_hint,
                pinned,
                is_active,
                is_live,
                waiting_count,
                is_selected,
            } => {
                let is_selected = *is_selected;
                let row_bg = if is_selected {
                    theme.bg_surface0
                } else {
                    theme.bg_mantle
                };
                let bar_glyph = if is_selected { "▎ " } else { "  " };
                let bar_fg = if is_selected && focused {
                    theme.border_focus
                } else {
                    theme.fg_muted
                };
                let (dot, dot_fg) = if *waiting_count > 0 {
                    (
                        if icon_style == "ascii" { "*" } else { "•" },
                        theme.command_accent,
                    )
                } else if *is_active || *is_live {
                    (
                        if icon_style == "ascii" { "o" } else { "•" },
                        theme.normal_accent,
                    )
                } else {
                    (".", theme.fg_muted)
                };
                let mut name_style = Style::default()
                    .bg(row_bg)
                    .fg(if is_selected || *is_active {
                        theme.fg_primary
                    } else {
                        theme.fg_secondary
                    });
                if (is_selected && focused) || *is_active {
                    name_style = name_style.add_modifier(Modifier::BOLD);
                }

                let pin_suffix = if *pinned { " *" } else { "" };
                let right_text = if *waiting_count > 0 {
                    format!("{waiting_count} waiting")
                } else {
                    sanitize_single_line(branch_hint.as_deref().unwrap_or(""))
                        .trim()
                        .to_string()
                };
                let right_fg = if *waiting_count > 0 {
                    theme.command_accent
                } else {
                    theme.fg_muted
                };
                let right_part = if right_text.is_empty() {
                    String::new()
                } else {
                    format!(" {right_text}")
                };

                let prefix = format!("{bar_glyph}{dot} ");
                let prefix_w = unicode_width::UnicodeWidthStr::width(prefix.as_str());
                let right_w = unicode_width::UnicodeWidthStr::width(right_part.as_str());
                let display_name = format!("{}{pin_suffix}", sanitize_single_line(name));

                let mut spans = vec![
                    Span::styled(
                        bar_glyph.to_string(),
                        Style::default().fg(bar_fg).bg(row_bg),
                    ),
                    Span::styled(
                        dot.to_string(),
                        Style::default()
                            .fg(dot_fg)
                            .bg(row_bg)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(" ".to_string(), name_style),
                ];

                if max_w > prefix_w {
                    let avail = max_w - prefix_w;
                    if !right_part.is_empty() && avail > right_w + 4 {
                        let name_budget = avail - right_w;
                        let clipped_name = truncate_to_width(&display_name, name_budget);
                        let name_w = unicode_width::UnicodeWidthStr::width(clipped_name.as_str());
                        let pad = " ".repeat(name_budget.saturating_sub(name_w));
                        spans.push(Span::styled(format!("{clipped_name}{pad}"), name_style));
                        spans.push(Span::styled(
                            right_part,
                            Style::default().fg(right_fg).bg(row_bg),
                        ));
                    } else {
                        let clipped = truncate_to_width(&display_name, avail);
                        let clipped_w = unicode_width::UnicodeWidthStr::width(clipped.as_str());
                        let pad = " ".repeat(avail.saturating_sub(clipped_w));
                        spans.push(Span::styled(format!("{clipped}{pad}"), name_style));
                    }
                }

                lines.push(Line::from(truncate_spans_to_width(spans, max_w)));
            }
        }
    }

    frame.render_widget(Paragraph::new(lines), body_rect);
}

fn render_workspaces_prompt(
    frame: &mut Frame<'_>,
    area: Rect,
    prompt: &WorkspacesPromptModalFrame,
    theme: &Theme,
) {
    if area.width < 10 || area.height < 5 {
        return;
    }

    use vix_core::WorktreeBaseMode;

    let is_new_wt = matches!(prompt, WorkspacesPromptModalFrame::NewWorktree { .. });
    let popup_width = (if is_new_wt { 58u16 } else { 52u16 })
        .min(area.width.saturating_sub(4))
        .max(area.width.min(10));
    let popup_height = (if is_new_wt { 7u16 } else { 6u16 })
        .min(area.height.saturating_sub(2))
        .max(5u16.min(area.height));
    let popup_x = area.x + (area.width.saturating_sub(popup_width)) / 2;
    let popup_y = area.y + (area.height.saturating_sub(popup_height)) / 2;
    let popup_rect = Rect::new(popup_x, popup_y, popup_width, popup_height);

    dim_backdrop(frame.buffer_mut(), area, theme);
    frame.render_widget(ratatui::widgets::Clear, popup_rect);
    fill_rect(
        frame.buffer_mut(),
        popup_rect,
        Style::default().bg(theme.bg_elevated).fg(theme.fg_primary),
    );

    let pad_x = if popup_rect.width >= 20 { 2u16 } else { 1u16 };
    let pad_y = u16::from(popup_rect.height >= 6);
    let cx = popup_rect.x + pad_x;
    let cw = popup_rect.width.saturating_sub(pad_x * 2);
    let cy = popup_rect.y + pad_y;
    let ch = popup_rect.height.saturating_sub(pad_y * 2);
    if cw == 0 || ch == 0 {
        return;
    }

    let (title_text, title_fg, hints): (&str, ratatui::style::Color, &[(&str, &str)]) = match prompt
    {
        WorkspacesPromptModalFrame::AddFolder { .. } => (
            "Add Workspace Folder",
            theme.fg_primary,
            &[("↵", "add"), ("esc", "cancel")],
        ),
        WorkspacesPromptModalFrame::NewWorktree { .. } => (
            "New Git Worktree",
            theme.fg_primary,
            &[
                ("↵", "create"),
                ("tab", "base"),
                ("ctrl+a", "+agent"),
                ("esc", "cancel"),
            ],
        ),
        WorkspacesPromptModalFrame::Rename { .. } => (
            "Rename Workspace",
            theme.fg_primary,
            &[("↵", "rename"), ("esc", "cancel")],
        ),
        WorkspacesPromptModalFrame::ConfirmRemoveLocal {
            force_warning: Some(_),
            ..
        } => (
            "Discard & Remove Workspace",
            theme.error_fg,
            &[("y", "discard"), ("n/esc", "cancel")],
        ),
        WorkspacesPromptModalFrame::ConfirmRemoveLocal { .. } => (
            "Remove Workspace",
            theme.command_accent,
            &[("y", "remove"), ("n/esc", "cancel")],
        ),
        WorkspacesPromptModalFrame::ConfirmRemoveWorktree {
            confirm_dirty_delete,
            ..
        } => (
            if *confirm_dirty_delete {
                "Delete Dirty Worktree"
            } else {
                "Remove Worktree"
            },
            theme.error_fg,
            if *confirm_dirty_delete {
                &[
                    ("D", "force delete"),
                    ("u", "unregister"),
                    ("n/esc", "cancel"),
                ]
            } else {
                &[("d", "delete"), ("u", "unregister"), ("n/esc", "cancel")]
            },
        ),
    };

    render_modal_header(
        frame,
        Rect::new(cx, cy, cw, 1),
        vec![Span::styled(
            title_text.to_string(),
            Style::default()
                .fg(title_fg)
                .bg(theme.bg_elevated)
                .add_modifier(Modifier::BOLD),
        )],
        "esc",
        theme.bg_elevated,
        theme,
    );

    if ch >= 2 {
        let input_row_y = cy + 1;
        match prompt {
            WorkspacesPromptModalFrame::AddFolder { window_text, .. }
            | WorkspacesPromptModalFrame::NewWorktree { window_text, .. }
            | WorkspacesPromptModalFrame::Rename { window_text, .. } => {
                let input_rect = Rect::new(cx, input_row_y, cw, 1);
                fill_rect(
                    frame.buffer_mut(),
                    input_rect,
                    Style::default().bg(theme.bg_surface0).fg(theme.fg_primary),
                );
                let prefix = if cw >= 8 { "  > " } else { "> " };
                frame.render_widget(
                    Paragraph::new(Line::from(vec![
                        Span::styled(
                            prefix.to_string(),
                            Style::default()
                                .fg(theme.normal_accent)
                                .bg(theme.bg_surface0)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            window_text.clone(),
                            Style::default().fg(theme.fg_primary).bg(theme.bg_surface0),
                        ),
                    ])),
                    input_rect,
                );
            }
            WorkspacesPromptModalFrame::ConfirmRemoveLocal {
                name,
                force_warning,
            } => {
                let text = if let Some(warning) = force_warning {
                    format!("'{name}' has {warning} — discard & remove?")
                } else {
                    format!("Remove '{name}' from list?")
                };
                let msg = truncate_to_width(&text, cw as usize);
                frame.render_widget(
                    Paragraph::new(Span::styled(
                        msg,
                        Style::default().fg(theme.fg_primary).bg(theme.bg_elevated),
                    )),
                    Rect::new(cx, input_row_y, cw, 1),
                );
            }
            WorkspacesPromptModalFrame::ConfirmRemoveWorktree {
                name,
                confirm_dirty_delete,
            } => {
                let text = if *confirm_dirty_delete {
                    format!("Uncommitted changes in '{name}' — delete?")
                } else {
                    format!("Remove worktree '{name}'?")
                };
                let msg = truncate_to_width(&text, cw as usize);
                frame.render_widget(
                    Paragraph::new(Span::styled(
                        msg,
                        Style::default().fg(theme.fg_primary).bg(theme.bg_elevated),
                    )),
                    Rect::new(cx, input_row_y, cw, 1),
                );
            }
        }
    }

    if let WorkspacesPromptModalFrame::NewWorktree {
        head_branch,
        has_origin_main,
        base_mode,
        ..
    } = prompt
        && ch >= 4
    {
        let base_label = match base_mode {
            WorktreeBaseMode::Head => {
                let br = head_branch.as_deref().unwrap_or("HEAD");
                format!("Base: HEAD ({br})")
            }
            WorktreeBaseMode::OriginMain => "Base: origin/main".to_string(),
        };
        let suffix = if *has_origin_main {
            "  (tab to toggle)"
        } else {
            ""
        };
        let line = truncate_to_width(&format!("{base_label}{suffix}"), cw as usize);
        frame.render_widget(
            Paragraph::new(Span::styled(
                line,
                Style::default().fg(theme.fg_muted).bg(theme.bg_elevated),
            )),
            Rect::new(cx, cy + 2, cw, 1),
        );
    }

    if ch >= 3 {
        let footer_y = cy + ch - 1;
        let spans = build_modal_footer_spans(hints, theme.bg_elevated, theme, cw as usize);
        frame.render_widget(
            Paragraph::new(Line::from(spans)),
            Rect::new(cx, footer_y, cw, 1),
        );
    }
}

fn render_git_prompt(
    frame: &mut Frame<'_>,
    area: Rect,
    prompt: &GitPromptModalFrame,
    theme: &Theme,
) {
    if area.width < 10 || area.height < 5 {
        return;
    }

    let is_comment_prompt = matches!(prompt, GitPromptModalFrame::Comment { .. });
    let popup_width = if is_comment_prompt {
        72u16
            .min(area.width.saturating_sub(4))
            .max(area.width.min(10))
    } else {
        60u16
            .min(area.width.saturating_sub(4))
            .max(area.width.min(10))
    };
    let popup_height = if is_comment_prompt {
        9u16.min(area.height.saturating_sub(2))
            .max(area.height.min(5))
    } else {
        6u16.min(area.height.saturating_sub(2))
            .max(5u16.min(area.height))
    };
    if popup_width < 4 || popup_height < 3 {
        return;
    }
    let popup_x = area.x + (area.width.saturating_sub(popup_width)) / 2;
    let popup_y = area.y + (area.height.saturating_sub(popup_height)) / 2;
    let popup_rect = Rect::new(popup_x, popup_y, popup_width, popup_height);

    dim_backdrop(frame.buffer_mut(), area, theme);
    frame.render_widget(ratatui::widgets::Clear, popup_rect);
    fill_rect(
        frame.buffer_mut(),
        popup_rect,
        Style::default().bg(theme.bg_elevated).fg(theme.fg_primary),
    );

    let pad_x = if popup_rect.width >= 24 {
        2u16
    } else if popup_rect.width >= 10 {
        1u16
    } else {
        0u16
    };
    let pad_y = u16::from(popup_rect.height >= if is_comment_prompt { 7 } else { 6 });
    let cx = popup_rect.x + pad_x;
    let cw = popup_rect.width.saturating_sub(pad_x * 2);
    let cy = popup_rect.y + pad_y;
    let ch = popup_rect.height.saturating_sub(pad_y * 2);
    if cw == 0 || ch == 0 {
        return;
    }

    let (title_text, title_fg, hints): (String, ratatui::style::Color, &[(&str, &str)]) =
        match prompt {
            GitPromptModalFrame::Commit { .. } => (
                "Git Commit".to_string(),
                theme.fg_primary,
                &[("↵", "commit"), ("esc", "cancel")],
            ),
            GitPromptModalFrame::Comment { title, .. } => (
                title.clone(),
                theme.fg_primary,
                &[("↵", "save"), ("esc", "cancel")],
            ),
            GitPromptModalFrame::DeleteComment { comment_id } => (
                format!("Delete Comment #{comment_id}?"),
                theme.error_fg,
                &[("y", "delete"), ("n/esc", "cancel")],
            ),
            GitPromptModalFrame::Discard { .. } => (
                "Confirm Discard".to_string(),
                theme.error_fg,
                &[("y", "discard"), ("n/esc", "cancel")],
            ),
        };

    render_modal_header(
        frame,
        Rect::new(cx, cy, cw, 1),
        vec![Span::styled(
            title_text,
            Style::default()
                .fg(title_fg)
                .bg(theme.bg_elevated)
                .add_modifier(Modifier::BOLD),
        )],
        "esc",
        theme.bg_elevated,
        theme,
    );

    let has_footer = ch >= 3;
    if has_footer {
        let footer_spans = build_modal_footer_spans(hints, theme.bg_elevated, theme, cw as usize);
        frame.render_widget(
            Paragraph::new(Line::from(footer_spans)),
            Rect::new(cx, cy + ch - 1, cw, 1),
        );
    }

    if ch >= 2 {
        match prompt {
            GitPromptModalFrame::Commit { window_text, .. } => {
                let input_rect = Rect::new(cx, cy + 1, cw, 1);
                fill_rect(
                    frame.buffer_mut(),
                    input_rect,
                    Style::default().bg(theme.bg_surface0).fg(theme.fg_primary),
                );
                let prefix = if cw >= 8 { "  > " } else { "> " };
                frame.render_widget(
                    Paragraph::new(Line::from(vec![
                        Span::styled(
                            prefix.to_string(),
                            Style::default()
                                .fg(theme.command_accent)
                                .bg(theme.bg_surface0)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            window_text.clone(),
                            Style::default().fg(theme.fg_primary).bg(theme.bg_surface0),
                        ),
                    ])),
                    input_rect,
                );
            }
            GitPromptModalFrame::Comment {
                input,
                cursor_display_width,
                ..
            } => {
                let input_h = if has_footer {
                    ch.saturating_sub(2)
                } else {
                    ch.saturating_sub(1)
                };
                if input_h > 0 {
                    let input_box = Rect::new(cx, cy + 1, cw, input_h);
                    fill_rect(
                        frame.buffer_mut(),
                        input_box,
                        Style::default().bg(theme.bg_surface0).fg(theme.fg_primary),
                    );
                    let in_pad = u16::from(input_box.width >= 12);
                    let text_rect = Rect::new(
                        input_box.x + in_pad,
                        input_box.y,
                        input_box.width.saturating_sub(in_pad * 2),
                        input_box.height,
                    );
                    if text_rect.width > 0 {
                        let (wrapped_lines, _, wy) = wrap_input_with_cursor(
                            input,
                            *cursor_display_width,
                            text_rect.width as usize,
                        );
                        let vis_rows = text_rect.height as usize;
                        let scroll_y = if wy >= vis_rows { wy + 1 - vis_rows } else { 0 };
                        let display_lines: Vec<Line> = wrapped_lines
                            .iter()
                            .skip(scroll_y)
                            .take(vis_rows)
                            .map(|s| {
                                Line::from(Span::styled(
                                    s.as_str(),
                                    Style::default().fg(theme.fg_primary).bg(theme.bg_surface0),
                                ))
                            })
                            .collect();
                        frame.render_widget(Paragraph::new(display_lines), text_rect);
                    }
                }
            }
            GitPromptModalFrame::DeleteComment { .. } => {
                let msg = truncate_to_width("Remove this review comment?", cw as usize);
                frame.render_widget(
                    Paragraph::new(Span::styled(
                        msg,
                        Style::default()
                            .fg(theme.fg_secondary)
                            .bg(theme.bg_elevated),
                    )),
                    Rect::new(cx, cy + 1, cw, 1),
                );
            }
            GitPromptModalFrame::Discard { target_desc } => {
                let msg =
                    truncate_to_width(&format!("Discard changes in {target_desc}?"), cw as usize);
                frame.render_widget(
                    Paragraph::new(Span::styled(
                        msg,
                        Style::default().fg(theme.fg_primary).bg(theme.bg_elevated),
                    )),
                    Rect::new(cx, cy + 1, cw, 1),
                );
            }
        }
    }
}

fn render_explorer_prompt(
    frame: &mut Frame<'_>,
    area: Rect,
    prompt: &ExplorerPromptModalFrame,
    theme: &Theme,
) {
    if area.width < 10 || area.height < 5 {
        return;
    }

    let popup_width = 50u16
        .min(area.width.saturating_sub(4))
        .max(area.width.min(10));
    let popup_height = 6u16
        .min(area.height.saturating_sub(2))
        .max(5u16.min(area.height));
    let popup_x = area.x + (area.width.saturating_sub(popup_width)) / 2;
    let popup_y = area.y + (area.height.saturating_sub(popup_height)) / 2;
    let popup_rect = Rect::new(popup_x, popup_y, popup_width, popup_height);

    dim_backdrop(frame.buffer_mut(), area, theme);
    frame.render_widget(ratatui::widgets::Clear, popup_rect);
    fill_rect(
        frame.buffer_mut(),
        popup_rect,
        Style::default().bg(theme.bg_elevated).fg(theme.fg_primary),
    );

    let pad_x = if popup_rect.width >= 20 { 2u16 } else { 1u16 };
    let pad_y = u16::from(popup_rect.height >= 6);
    let cx = popup_rect.x + pad_x;
    let cw = popup_rect.width.saturating_sub(pad_x * 2);
    let cy = popup_rect.y + pad_y;
    let ch = popup_rect.height.saturating_sub(pad_y * 2);
    if cw == 0 || ch == 0 {
        return;
    }

    let (title_text, title_fg, hints): (&str, ratatui::style::Color, &[(&str, &str)]) = match prompt
    {
        ExplorerPromptModalFrame::Create { .. } => (
            "New File / Dir",
            theme.fg_primary,
            &[("↵", "create"), ("/", "dir"), ("esc", "cancel")],
        ),
        ExplorerPromptModalFrame::Rename { .. } => (
            "Rename",
            theme.fg_primary,
            &[("↵", "rename"), ("esc", "cancel")],
        ),
        ExplorerPromptModalFrame::Delete { .. } => (
            "Confirm Delete",
            theme.error_fg,
            &[("y", "delete"), ("n/esc", "cancel")],
        ),
    };

    render_modal_header(
        frame,
        Rect::new(cx, cy, cw, 1),
        vec![Span::styled(
            title_text.to_string(),
            Style::default()
                .fg(title_fg)
                .bg(theme.bg_elevated)
                .add_modifier(Modifier::BOLD),
        )],
        "esc",
        theme.bg_elevated,
        theme,
    );

    if ch >= 2 {
        let input_y = cy + 1;
        match prompt {
            ExplorerPromptModalFrame::Create { window_text, .. }
            | ExplorerPromptModalFrame::Rename { window_text, .. } => {
                let input_rect = Rect::new(cx, input_y, cw, 1);
                fill_rect(
                    frame.buffer_mut(),
                    input_rect,
                    Style::default().bg(theme.bg_surface0).fg(theme.fg_primary),
                );
                let prefix = if cw >= 8 { "  > " } else { "> " };
                frame.render_widget(
                    Paragraph::new(Line::from(vec![
                        Span::styled(
                            prefix.to_string(),
                            Style::default()
                                .fg(theme.normal_accent)
                                .bg(theme.bg_surface0)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            window_text.clone(),
                            Style::default().fg(theme.fg_primary).bg(theme.bg_surface0),
                        ),
                    ])),
                    input_rect,
                );
            }
            ExplorerPromptModalFrame::Delete { name, is_dir } => {
                let dir_suffix = if *is_dir {
                    " (directory & contents)"
                } else {
                    ""
                };
                let msg = truncate_to_width(&format!("Delete '{name}'?{dir_suffix}"), cw as usize);
                frame.render_widget(
                    Paragraph::new(Span::styled(
                        msg,
                        Style::default().fg(theme.fg_primary).bg(theme.bg_elevated),
                    )),
                    Rect::new(cx, input_y, cw, 1),
                );
            }
        }
    }

    if ch >= 3 {
        let spans = build_modal_footer_spans(hints, theme.bg_elevated, theme, cw as usize);
        frame.render_widget(
            Paragraph::new(Line::from(spans)),
            Rect::new(cx, cy + ch - 1, cw, 1),
        );
    }
}

fn render_attention_toast(
    frame: &mut Frame<'_>,
    workspace: Rect,
    toast: &vix_core::AttentionToast,
    theme: &Theme,
) {
    if workspace.width < 16 || workspace.height < 3 {
        return;
    }
    let toast_h = 2u16;
    let toast_y = workspace.y + 1;
    if toast_y.saturating_add(toast_h) > workspace.bottom() {
        return;
    }

    let accent_fg = match toast.kind {
        vix_core::AttentionKind::Auth => theme.error_fg,
        _ => theme.command_accent,
    };
    let clean_title = sanitize_single_line(&toast.title);
    let clean_msg = sanitize_single_line(&toast.message);

    let right_inset = if workspace.width >= 20 { 2u16 } else { 0u16 };
    let max_w = workspace
        .width
        .saturating_sub(right_inset + 2)
        .min(56)
        .max(workspace.width.saturating_sub(right_inset).min(16));
    let title_w = unicode_width::UnicodeWidthStr::width(clean_title.as_str());
    let msg_w = unicode_width::UnicodeWidthStr::width(clean_msg.as_str());
    let desired_w = (2 + title_w + 9).max(2 + msg_w + 2) as u16;
    let toast_w = desired_w.clamp(18.min(max_w), max_w);
    if toast_w < 8 {
        return;
    }

    let toast_x = workspace
        .right()
        .saturating_sub(toast_w + right_inset)
        .max(workspace.x);
    let toast_rect = Rect::new(toast_x, toast_y, toast_w, toast_h);

    frame.render_widget(ratatui::widgets::Clear, toast_rect);
    fill_rect(
        frame.buffer_mut(),
        toast_rect,
        Style::default().bg(theme.bg_surface0).fg(theme.fg_primary),
    );

    let bar_style = Style::default()
        .fg(accent_fg)
        .bg(theme.bg_surface0)
        .add_modifier(Modifier::BOLD);
    let show_hint = toast_w >= 18;
    let hint_reserve = if show_hint { 9usize } else { 2usize };
    let title_budget = (toast_w as usize).saturating_sub(2 + hint_reserve);
    let disp_title = truncate_to_width(&clean_title, title_budget);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("▎ ".to_string(), bar_style),
            Span::styled(
                disp_title,
                Style::default()
                    .fg(theme.fg_primary)
                    .bg(theme.bg_surface0)
                    .add_modifier(Modifier::BOLD),
            ),
        ])),
        Rect::new(
            toast_rect.x,
            toast_rect.y,
            toast_w.saturating_sub(if show_hint { 7 } else { 0 }),
            1,
        ),
    );
    if show_hint {
        frame.render_widget(
            Paragraph::new(Span::styled(
                "spc a".to_string(),
                Style::default()
                    .fg(theme.fg_secondary)
                    .bg(theme.bg_surface0),
            )),
            Rect::new(toast_rect.right().saturating_sub(7), toast_rect.y, 5, 1),
        );
    }

    let msg_budget = (toast_w as usize).saturating_sub(4);
    let disp_msg = truncate_to_width(&clean_msg, msg_budget);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("▎ ".to_string(), bar_style),
            Span::styled(
                disp_msg,
                Style::default()
                    .fg(theme.fg_secondary)
                    .bg(theme.bg_surface0),
            ),
        ])),
        Rect::new(toast_rect.x, toast_rect.y + 1, toast_w, 1),
    );
}

fn render_hover_popup(frame: &mut Frame<'_>, hp: &HoverPopupFrame, theme: &Theme) {
    let rect = from_layout_rect(hp.rect);
    if rect.width == 0 || rect.height == 0 {
        return;
    }

    frame.render_widget(ratatui::widgets::Clear, rect);
    fill_rect(
        frame.buffer_mut(),
        rect,
        Style::default().bg(theme.bg_elevated).fg(theme.fg_primary),
    );

    let inner = from_layout_rect(hp.inner_rect);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let inner_h = inner.height as usize;
    for (i, line) in hp.lines.iter().take(inner_h).enumerate() {
        let row_rect = Rect::new(inner.x, inner.y + i as u16, inner.width, 1);
        let bg = if line.is_code {
            theme.hover_code_bg
        } else {
            theme.bg_elevated
        };
        let row_style = Style::default().bg(bg).fg(theme.fg_primary);
        fill_rect(frame.buffer_mut(), row_rect, row_style);
        let disp = truncate_to_width(&line.text, inner.width as usize);
        frame.render_widget(Paragraph::new(Span::styled(disp, row_style)), row_rect);
    }

    let footer_row = Rect::new(inner.x, rect.bottom().saturating_sub(1), inner.width, 1);
    let end = hp.visible_start.saturating_add(hp.lines.len());
    let scroll_ind = if hp.total_lines > inner_h {
        format!("[{}-{}/{}] ", hp.visible_start + 1, end, hp.total_lines)
    } else {
        String::new()
    };
    let muted = Style::default().fg(theme.fg_muted).bg(theme.bg_elevated);
    let sec = Style::default()
        .fg(theme.fg_secondary)
        .bg(theme.bg_elevated);
    let mut hint_spans = Vec::new();
    if !scroll_ind.is_empty() {
        hint_spans.push(Span::styled(scroll_ind, muted));
    }
    if hp.focused {
        hint_spans.push(Span::styled("j/k".to_string(), sec));
        hint_spans.push(Span::styled(" scroll  ".to_string(), muted));
        hint_spans.push(Span::styled("esc".to_string(), sec));
        hint_spans.push(Span::styled(" close".to_string(), muted));
    } else {
        hint_spans.push(Span::styled("K".to_string(), sec));
        hint_spans.push(Span::styled(" focus".to_string(), muted));
    }
    let clipped_hints = truncate_spans_to_width(hint_spans, footer_row.width as usize);
    let hints_w: usize = clipped_hints
        .iter()
        .map(|s| unicode_width::UnicodeWidthStr::width(s.content.as_ref()))
        .sum();
    let hx = footer_row.right().saturating_sub(hints_w as u16);
    frame.render_widget(
        Paragraph::new(Line::from(clipped_hints)),
        Rect::new(hx, footer_row.y, hints_w as u16, 1),
    );
}

fn render_lsp_picker(
    frame: &mut Frame<'_>,
    area: Rect,
    picker: &LspPickerModalFrame,
    theme: &Theme,
) {
    if area.width < 12 || area.height < 5 {
        return;
    }

    let modal_w = (area.width as usize * 9 / 10)
        .clamp(40, 140)
        .min(area.width as usize) as u16;
    let modal_h = (area.height as usize * 4 / 5)
        .clamp(10, 34)
        .min(area.height as usize) as u16;
    let modal_x = area.x + (area.width.saturating_sub(modal_w)) / 2;
    let modal_y = area.y + (area.height.saturating_sub(modal_h)) / 2;
    let modal_rect = Rect::new(modal_x, modal_y, modal_w, modal_h);

    dim_backdrop(frame.buffer_mut(), area, theme);
    frame.render_widget(ratatui::widgets::Clear, modal_rect);
    fill_rect(
        frame.buffer_mut(),
        modal_rect,
        Style::default().bg(theme.bg_elevated).fg(theme.fg_primary),
    );

    let pad_x = if modal_rect.width >= 24 {
        2u16
    } else if modal_rect.width >= 12 {
        1u16
    } else {
        0u16
    };
    let pad_y = u16::from(modal_rect.height >= 8);
    let content = Rect::new(
        modal_rect.x + pad_x,
        modal_rect.y + pad_y,
        modal_rect.width.saturating_sub(pad_x * 2),
        modal_rect.height.saturating_sub(pad_y * 2),
    );
    if content.width == 0 || content.height == 0 {
        return;
    }

    let muted = Style::default().fg(theme.fg_muted).bg(theme.bg_elevated);
    let (base_title, scope_pill) = match &picker.kind {
        vix_core::lsp::ui_state::LspPickerKind::Locations { title } => (title.clone(), None),
        vix_core::lsp::ui_state::LspPickerKind::Diagnostics { scope } => {
            let s = match scope {
                vix_core::lsp::ui_state::DiagnosticScope::Buffer => "Buffer",
                vix_core::lsp::ui_state::DiagnosticScope::Workspace => "Workspace",
            };
            ("Diagnostics".to_string(), Some(s))
        }
    };

    let mut title_spans = vec![Span::styled(
        base_title,
        Style::default()
            .fg(theme.fg_primary)
            .bg(theme.bg_elevated)
            .add_modifier(Modifier::BOLD),
    )];
    if let Some(s) = scope_pill {
        title_spans.push(Span::styled(
            format!("  {s}"),
            Style::default()
                .fg(theme.fg_secondary)
                .bg(theme.bg_elevated),
        ));
    }
    title_spans.push(Span::styled(format!("  ({})", picker.total_items), muted));

    render_modal_header(
        frame,
        Rect::new(content.x, content.y, content.width, 1),
        title_spans,
        "esc",
        theme.bg_elevated,
        theme,
    );

    let has_footer = content.height >= 4;
    if has_footer {
        let hints: &[(&str, &str)] = match &picker.kind {
            vix_core::lsp::ui_state::LspPickerKind::Diagnostics { .. } => &[
                ("j/k", "select"),
                ("↵", "jump"),
                ("tab", "scope"),
                ("esc", "close"),
            ],
            vix_core::lsp::ui_state::LspPickerKind::Locations { .. } => {
                &[("j/k", "select"), ("↵", "jump"), ("esc", "close")]
            }
        };
        let footer_spans =
            build_modal_footer_spans(hints, theme.bg_elevated, theme, content.width as usize);
        frame.render_widget(
            Paragraph::new(Line::from(footer_spans)),
            Rect::new(content.x, content.bottom() - 1, content.width, 1),
        );
    }

    let gap_top = u16::from(content.height >= 6);
    let body_y = content.y + 1 + gap_top;
    let body_end = if has_footer {
        content.bottom() - 1
    } else {
        content.bottom()
    };
    if body_y >= body_end {
        return;
    }
    let mut inner = Rect::new(content.x, body_y, content.width, body_end - body_y);

    let narrow = inner.width < 56;
    let mut detail_rect = None;
    if !picker.selected_detail.is_empty() {
        let detail_lines = picker
            .selected_detail
            .lines()
            .count()
            .clamp(1, (inner.height as usize / 3).max(1));
        let h = detail_lines as u16;
        if inner.height > h + 2 {
            if narrow {
                detail_rect = Some(Rect::new(
                    inner.x,
                    inner.y + inner.height - h,
                    inner.width,
                    h,
                ));
                inner.height -= h + 1;
            } else {
                let lw = inner.width / 2;
                let pw = inner.width.saturating_sub(lw + 1);
                detail_rect = Some(Rect::new(inner.x + lw + 1, inner.y, pw, h));
            }
        }
    }

    let (list_rect, mut preview_rect) = if narrow {
        (inner, None)
    } else {
        let lw = inner.width / 2;
        let pw = inner.width.saturating_sub(lw + 1);
        let list_rect = Rect::new(inner.x, inner.y, lw, inner.height);
        let div_x = inner.x + lw;
        let preview_rect = Rect::new(inner.x + lw + 1, inner.y, pw, inner.height);

        let div_style = Style::default()
            .fg(theme.border_subtle)
            .bg(theme.bg_elevated);
        for y in 0..inner.height {
            if let Some(cell) = frame.buffer_mut().cell_mut((div_x, inner.y + y)) {
                cell.set_symbol("▏");
                cell.set_style(div_style);
            }
        }
        (list_rect, Some(preview_rect))
    };

    if let Some(d_rect) = detail_rect {
        let wrapped_detail = vix_core::lsp::ui_state::wrap_hover_lines(
            &picker
                .selected_detail
                .lines()
                .map(|s| s.to_string())
                .collect::<Vec<_>>(),
            d_rect.width as usize,
        );
        for (i, (line, _)) in wrapped_detail
            .into_iter()
            .take(d_rect.height as usize)
            .enumerate()
        {
            let disp = truncate_to_width(&line, d_rect.width as usize);
            frame.render_widget(
                Paragraph::new(Span::styled(
                    disp,
                    Style::default()
                        .fg(theme.fg_secondary)
                        .bg(theme.bg_elevated),
                )),
                Rect::new(d_rect.x, d_rect.y + i as u16, d_rect.width, 1),
            );
        }
        if !narrow && let Some(p_rect) = preview_rect.as_mut() {
            p_rect.y += d_rect.height + 1;
            p_rect.height = p_rect.height.saturating_sub(d_rect.height + 1);
        }
    }

    if list_rect.width > 0 && list_rect.height > 0 {
        let max_items = list_rect.height as usize;
        for (i, item) in picker.rows.iter().take(max_items).enumerate() {
            let is_selected = item.is_selected;
            let row_bg = if is_selected {
                theme.selection_bg
            } else {
                theme.bg_elevated
            };
            let row_rect = Rect::new(list_rect.x, list_rect.y + i as u16, list_rect.width, 1);
            if is_selected {
                fill_rect(
                    frame.buffer_mut(),
                    row_rect,
                    Style::default().bg(row_bg).fg(theme.fg_primary),
                );
            }

            let (icon, fg) = if let Some(sev) = item.severity {
                match sev {
                    vix_core::lsp::protocol::DiagnosticSeverity::Error => {
                        ("E ", theme.diag_error_fg)
                    }
                    vix_core::lsp::protocol::DiagnosticSeverity::Warning => {
                        ("W ", theme.diag_warn_fg)
                    }
                    vix_core::lsp::protocol::DiagnosticSeverity::Information => {
                        ("I ", theme.diag_info_fg)
                    }
                    vix_core::lsp::protocol::DiagnosticSeverity::Hint => ("H ", theme.diag_hint_fg),
                }
            } else {
                ("  ", theme.fg_muted)
            };

            let bar = if is_selected { "▎ " } else { "  " };
            let bar_style = if is_selected {
                Style::default()
                    .fg(theme.normal_accent)
                    .bg(row_bg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.fg_muted).bg(row_bg)
            };

            let path_str =
                if let vix_core::lsp::ui_state::LspPickerKind::Diagnostics { .. } = picker.kind {
                    format!("{}:{} ", item.display_path, item.line)
                } else {
                    format!("{}:{}:{} ", item.display_path, item.line, item.col)
                };

            let label_fg = if is_selected {
                theme.fg_primary
            } else {
                theme.fg_secondary
            };
            let spans = truncate_spans_to_width(
                vec![
                    Span::styled(bar.to_string(), bar_style),
                    Span::styled(icon.to_string(), Style::default().fg(fg).bg(row_bg)),
                    Span::styled(
                        path_str,
                        Style::default().fg(theme.command_accent).bg(row_bg),
                    ),
                    Span::styled(item.label.clone(), Style::default().fg(label_fg).bg(row_bg)),
                ],
                list_rect.width as usize,
            );
            frame.render_widget(Paragraph::new(Line::from(spans)), row_rect);
        }
    }

    if let Some(p_rect) = preview_rect
        && p_rect.width > 0
        && p_rect.height > 0
    {
        if picker.preview_lines.is_empty() {
            let msg = "No preview available";
            if p_rect.width as usize >= msg.len() {
                frame.render_widget(
                    Paragraph::new(msg)
                        .style(muted)
                        .alignment(Alignment::Center),
                    Rect::new(p_rect.x, p_rect.y + p_rect.height / 2, p_rect.width, 1),
                );
            }
        } else {
            let p_height = p_rect.height as usize;
            for (i, line) in picker.preview_lines.iter().take(p_height).enumerate() {
                let row_rect = Rect::new(p_rect.x, p_rect.y + i as u16, p_rect.width, 1);
                let row_bg = if line.is_match {
                    theme.selection_bg
                } else {
                    theme.bg_elevated
                };
                if line.is_match {
                    fill_rect(
                        frame.buffer_mut(),
                        row_rect,
                        Style::default().bg(row_bg).fg(theme.fg_primary),
                    );
                }
                let num_fg = if line.is_match {
                    theme.fg_primary
                } else {
                    theme.fg_muted
                };
                let text_fg = if line.is_match {
                    theme.fg_primary
                } else {
                    theme.fg_secondary
                };
                let spans = truncate_spans_to_width(
                    vec![
                        Span::styled(
                            format!(" {:>3}  ", line.line_num),
                            Style::default().fg(num_fg).bg(row_bg),
                        ),
                        Span::styled(line.text.clone(), Style::default().fg(text_fg).bg(row_bg)),
                    ],
                    p_rect.width as usize,
                );
                frame.render_widget(Paragraph::new(Line::from(spans)), row_rect);
            }
        }
    }
}

fn render_global_search(
    frame: &mut Frame<'_>,
    area: Rect,
    gs: &GlobalSearchModalFrame,
    theme: &Theme,
) {
    if area.width < 12 || area.height < 5 {
        return;
    }

    use vix_core::GlobalSearchFilter;

    let modal_w = (area.width as usize * 9 / 10)
        .clamp(40, 140)
        .min(area.width as usize) as u16;
    let modal_h = (area.height as usize * 4 / 5)
        .clamp(10, 34)
        .min(area.height as usize) as u16;
    let modal_x = area.x + (area.width.saturating_sub(modal_w)) / 2;
    let modal_y = area.y + (area.height.saturating_sub(modal_h)) / 2;
    let modal_rect = Rect::new(modal_x, modal_y, modal_w, modal_h);

    dim_backdrop(frame.buffer_mut(), area, theme);
    frame.render_widget(ratatui::widgets::Clear, modal_rect);
    fill_rect(
        frame.buffer_mut(),
        modal_rect,
        Style::default().bg(theme.bg_elevated).fg(theme.fg_primary),
    );

    let pad_x = if modal_rect.width >= 24 {
        2u16
    } else if modal_rect.width >= 12 {
        1u16
    } else {
        0u16
    };
    let pad_y = u16::from(modal_rect.height >= 10);
    let inner = Rect::new(
        modal_rect.x + pad_x,
        modal_rect.y + pad_y,
        modal_rect.width.saturating_sub(pad_x * 2),
        modal_rect.height.saturating_sub(pad_y * 2),
    );
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let muted = Style::default().fg(theme.fg_muted).bg(theme.bg_elevated);
    let active_pill_style = Style::default()
        .fg(theme.command_accent)
        .bg(theme.bg_elevated)
        .add_modifier(Modifier::BOLD);

    let mut top_spans: Vec<Span<'static>> = Vec::new();
    let filter_pills = [
        (GlobalSearchFilter::All, "All"),
        (GlobalSearchFilter::Files, "Files"),
        (GlobalSearchFilter::Buffers, "Buffers"),
        (GlobalSearchFilter::Agents, "Agents"),
        (GlobalSearchFilter::Terminals, "Terms"),
    ];
    for (idx, (kind, label)) in filter_pills.iter().enumerate() {
        if idx > 0 {
            top_spans.push(Span::styled(" · ", muted));
        }
        let st = if gs.filter == *kind {
            active_pill_style
        } else {
            muted
        };
        top_spans.push(Span::styled((*label).to_string(), st));
    }

    let hits_label = if gs.truncated {
        format!("{}+ hits · truncated", gs.total_hits)
    } else if gs.total_hits == 1 {
        "1 hit".to_string()
    } else {
        format!("{} hits", gs.total_hits)
    };
    let regex_label = if gs.regex_mode { "Regex" } else { "Literal" };
    let hidden_suffix = if gs.include_hidden { " · Hidden" } else { "" };
    top_spans.push(Span::styled(
        format!(
            " ({hits_label} · {} · {regex_label}{hidden_suffix})",
            gs.case_mode.label()
        ),
        muted,
    ));
    if gs.scanning {
        top_spans.push(Span::styled(" [scanning…]".to_string(), active_pill_style));
    }

    render_modal_header(
        frame,
        Rect::new(inner.x, inner.y, inner.width, 1),
        top_spans,
        "esc",
        theme.bg_elevated,
        theme,
    );

    if inner.height <= 1 {
        return;
    }

    let prompt_y = inner.y + 1;
    let prompt_rect = Rect::new(inner.x, prompt_y, inner.width, 1);
    fill_rect(
        frame.buffer_mut(),
        prompt_rect,
        Style::default().bg(theme.bg_surface0).fg(theme.fg_primary),
    );
    let prompt_prefix_style = if gs.nav_mode {
        Style::default().fg(theme.fg_muted).bg(theme.bg_surface0)
    } else {
        Style::default()
            .fg(theme.command_accent)
            .bg(theme.bg_surface0)
            .add_modifier(Modifier::BOLD)
    };
    let mode_badge = if gs.nav_mode { "[NAV]" } else { "[EDIT]" };
    let mode_badge_style = if gs.nav_mode {
        Style::default()
            .fg(theme.normal_accent)
            .bg(theme.bg_surface0)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(theme.command_accent)
            .bg(theme.bg_surface0)
            .add_modifier(Modifier::BOLD)
    };
    let show_mode_badge = inner.width >= 20;
    let badge_reserve = if show_mode_badge {
        mode_badge.len() + 2
    } else {
        0
    };
    let prefix = if inner.width >= 14 { "  > " } else { "> " };
    let prefix_w = unicode_width::UnicodeWidthStr::width(prefix);
    if (inner.width as usize) > prefix_w {
        let prompt_line = Line::from(vec![
            Span::styled(prefix.to_string(), prompt_prefix_style),
            Span::styled(
                gs.prompt_window.clone(),
                Style::default().fg(theme.fg_primary).bg(theme.bg_surface0),
            ),
        ]);
        let prompt_w = inner.width.saturating_sub(badge_reserve as u16);
        frame.render_widget(
            Paragraph::new(prompt_line),
            Rect::new(inner.x, prompt_y, prompt_w, 1),
        );
        if show_mode_badge {
            let badge_w = mode_badge.len() as u16;
            let badge_x = inner.right().saturating_sub(badge_w + 1);
            frame.render_widget(
                Paragraph::new(Span::styled(mode_badge, mode_badge_style)),
                Rect::new(badge_x, prompt_y, badge_w, 1),
            );
        }
    } else {
        frame.render_widget(
            Paragraph::new(truncate_to_width(">", inner.width as usize)).style(prompt_prefix_style),
            prompt_rect,
        );
    }

    let has_footer = inner.height >= 4;
    if has_footer {
        let hints: &[(&str, &str)] = if gs.nav_mode {
            &[
                ("j/k", "move"),
                ("g/G", "top/end"),
                ("↵", "open"),
                ("v/s", "split"),
                ("i", "edit"),
                ("tab", "filter"),
                ("c/r/h", "opts"),
                ("esc/q", "close"),
            ]
        } else {
            &[
                ("esc", "nav"),
                ("↵", "open"),
                ("ctrl+v/s", "split"),
                ("tab", "filter"),
                ("ctrl+t", "case"),
                ("ctrl+r", "regex"),
                ("alt+h", "hidden"),
            ]
        };
        let footer_spans =
            build_modal_footer_spans(hints, theme.bg_elevated, theme, inner.width as usize);
        frame.render_widget(
            Paragraph::new(Line::from(footer_spans)),
            Rect::new(inner.x, inner.bottom() - 1, inner.width, 1),
        );
    }

    let gap_top = u16::from(inner.height >= 7);
    let mut body_y = inner.y + 2 + gap_top;
    let body_end = if has_footer {
        inner.bottom() - 1
    } else {
        inner.bottom()
    };
    if body_y >= body_end {
        return;
    }
    let mut body_h = body_end - body_y;

    let show_preview = inner.width >= 72 && gs.total_hits > 0;
    let left_w = if show_preview {
        (inner.width - 1) / 2
    } else {
        inner.width
    };

    if let Some(ref err) = gs.error {
        let clean_err = sanitize_single_line(err);
        let banner = truncate_to_width(&format!(" ✖ {clean_err}"), inner.width as usize);
        frame.render_widget(
            Paragraph::new(banner).style(
                Style::default()
                    .fg(theme.error_fg)
                    .bg(theme.bg_elevated)
                    .add_modifier(Modifier::BOLD),
            ),
            Rect::new(inner.x, body_y, inner.width, 1),
        );
        body_y = body_y.saturating_add(1);
        body_h = body_h.saturating_sub(1);
        if body_h == 0 {
            return;
        }
    }

    let list_rect = Rect::new(inner.x, body_y, left_w, body_h);
    let preview_rect = if show_preview {
        let divider_x = inner.x + left_w;
        let div_style = Style::default()
            .fg(theme.border_subtle)
            .bg(theme.bg_elevated);
        for row in 0..body_h {
            if let Some(cell) = frame.buffer_mut().cell_mut((divider_x, body_y + row)) {
                cell.set_symbol("▏");
                cell.set_style(div_style);
            }
        }
        let right_w = inner.width.saturating_sub(left_w + 1);
        Some(Rect::new(divider_x + 1, body_y, right_w, body_h))
    } else {
        None
    };

    let match_style = Style::default()
        .bg(theme.search_current_bg)
        .fg(theme.search_current_fg)
        .add_modifier(Modifier::BOLD);

    if gs.total_hits == 0 {
        if gs.error.is_none() && list_rect.height > 0 && list_rect.width > 0 {
            let empty_msg = if gs.query_is_empty {
                "Type to search files, open buffers, agents & terminals..."
            } else if gs.scanning {
                "Searching…"
            } else {
                "No matches found"
            };
            frame.render_widget(
                Paragraph::new(truncate_to_width(empty_msg, list_rect.width as usize)).style(muted),
                Rect::new(list_rect.x, list_rect.y, list_rect.width, 1),
            );
        }
    } else {
        let visible_rows = list_rect.height as usize;
        for (i, hit) in gs.rows.iter().take(visible_rows).enumerate() {
            let is_selected = hit.is_selected;
            let row_bg = if is_selected {
                theme.selection_bg
            } else {
                theme.bg_elevated
            };
            let row_rect = Rect::new(list_rect.x, list_rect.y + i as u16, list_rect.width, 1);
            if is_selected {
                fill_rect(
                    frame.buffer_mut(),
                    row_rect,
                    Style::default().bg(row_bg).fg(theme.fg_primary),
                );
            }

            let file_badge_style = if is_selected {
                Style::default().fg(theme.fg_primary).bg(row_bg)
            } else {
                Style::default().fg(theme.fg_muted).bg(row_bg)
            };
            let (badge, badge_style) = match hit.badge_kind {
                GlobalSearchBadgeKind::File => ("[FILE]", file_badge_style),
                GlobalSearchBadgeKind::DirtyBuffer => (
                    "[BUF+]",
                    Style::default()
                        .fg(theme.command_accent)
                        .bg(row_bg)
                        .add_modifier(Modifier::BOLD),
                ),
                GlobalSearchBadgeKind::CleanBuffer => {
                    ("[BUF]", Style::default().fg(theme.normal_accent).bg(row_bg))
                }
                GlobalSearchBadgeKind::Agent => (
                    "[AGNT]",
                    Style::default()
                        .fg(theme.agents_accent)
                        .bg(row_bg)
                        .add_modifier(Modifier::BOLD),
                ),
                GlobalSearchBadgeKind::Terminal => (
                    "[TERM]",
                    Style::default()
                        .fg(theme.terminal_accent)
                        .bg(row_bg)
                        .add_modifier(Modifier::BOLD),
                ),
            };

            let caret = if is_selected { "▎ " } else { "  " };
            let caret_style = if is_selected {
                Style::default()
                    .fg(theme.normal_accent)
                    .bg(row_bg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.fg_muted).bg(row_bg)
            };

            let mut spans: Vec<Span<'static>> = vec![
                Span::styled(caret.to_string(), caret_style),
                Span::styled(badge.to_string(), badge_style),
                Span::styled(" ".to_string(), Style::default().bg(row_bg)),
            ];

            let prefix_w = 2 + badge.len() + 1;
            let row_w = list_rect.width as usize;
            let rem = row_w.saturating_sub(prefix_w);

            if rem > 0 {
                let trim_cap = if hit.match_byte_range.0 < hit.match_byte_range.1 {
                    hit.match_byte_range.0.min(hit.line_text.len())
                } else {
                    hit.line_text.len()
                };
                let lead_bytes = hit
                    .line_text
                    .char_indices()
                    .take_while(|&(idx, c)| idx < trim_cap && c.is_whitespace())
                    .map(|(idx, c)| idx + c.len_utf8())
                    .last()
                    .unwrap_or(0);
                let rest = &hit.line_text[lead_bytes..];
                let trail_floor = hit
                    .match_byte_range
                    .1
                    .saturating_sub(lead_bytes)
                    .min(rest.len());
                let trimmed_end = rest.trim_end();
                let snippet = if trimmed_end.len() >= trail_floor {
                    trimmed_end
                } else {
                    let mut end = trail_floor;
                    while end < rest.len() && !rest.is_char_boundary(end) {
                        end += 1;
                    }
                    &rest[..end]
                };
                let adj_range = (
                    hit.match_byte_range
                        .0
                        .saturating_sub(lead_bytes)
                        .min(snippet.len()),
                    hit.match_byte_range
                        .1
                        .saturating_sub(lead_bytes)
                        .min(snippet.len()),
                );

                let loc_full = format!("{}:{}", hit.target_label, hit.line + 1);
                let max_loc_w = if !snippet.is_empty() && rem >= 16 {
                    (rem / 2).max(12).min(rem)
                } else {
                    rem
                };
                let loc_disp = truncate_to_width(&loc_full, max_loc_w);
                let loc_w = unicode_width::UnicodeWidthStr::width(loc_disp.as_str());
                let loc_style = if is_selected {
                    Style::default()
                        .fg(theme.fg_primary)
                        .bg(row_bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.fg_primary).bg(row_bg)
                };
                spans.push(Span::styled(loc_disp, loc_style));

                let after_loc = rem.saturating_sub(loc_w);
                if !snippet.is_empty() && after_loc > 2 {
                    spans.push(Span::styled("  ".to_string(), Style::default().bg(row_bg)));
                    let snippet_w = after_loc - 2;
                    let snippet_normal_style = if is_selected {
                        Style::default().fg(theme.fg_primary).bg(row_bg)
                    } else {
                        Style::default().fg(theme.fg_muted).bg(row_bg)
                    };
                    push_highlighted_truncated_spans(
                        &mut spans,
                        snippet,
                        Some(adj_range),
                        snippet_w,
                        snippet_normal_style,
                        match_style,
                    );
                }
            }

            let final_spans = truncate_spans_to_width(spans, row_w);
            frame.render_widget(Paragraph::new(Line::from(final_spans)), row_rect);
        }
    }

    if let Some(p_rect) = preview_rect {
        if p_rect.width == 0 || p_rect.height == 0 {
            return;
        }
        let pw = p_rect.width as usize;
        if let Some(ref preview) = gs.preview {
            let header = truncate_to_width(&format!(" {}", preview.title), pw);
            frame.render_widget(
                Paragraph::new(header).style(
                    Style::default()
                        .fg(theme.fg_primary)
                        .bg(theme.bg_elevated)
                        .add_modifier(Modifier::BOLD),
                ),
                Rect::new(p_rect.x, p_rect.y, p_rect.width, 1),
            );

            let (lines_start_y, avail_lines) = if p_rect.height >= 4 {
                (p_rect.y + 2, (p_rect.height - 2) as usize)
            } else {
                (p_rect.y + 1, p_rect.height.saturating_sub(1) as usize)
            };

            if avail_lines > 0 && !preview.lines.is_empty() {
                let num_w = preview.num_width;
                for (row, pl) in preview.lines.iter().take(avail_lines).enumerate() {
                    let row_bg = if pl.is_match {
                        theme.selection_bg
                    } else {
                        theme.bg_elevated
                    };
                    let row_rect = Rect::new(p_rect.x, lines_start_y + row as u16, p_rect.width, 1);
                    if pl.is_match {
                        fill_rect(
                            frame.buffer_mut(),
                            row_rect,
                            Style::default().bg(row_bg).fg(theme.fg_primary),
                        );
                    }
                    let ind = if pl.is_match { "▸" } else { " " };
                    let ind_style = if pl.is_match {
                        Style::default()
                            .fg(theme.command_accent)
                            .bg(row_bg)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(theme.fg_muted).bg(row_bg)
                    };
                    let num_str = format!("{:>width$} ", pl.line_num, width = num_w);
                    let prefix_w = 1 + 1 + num_str.len();

                    let num_style = if pl.is_match {
                        Style::default().fg(theme.fg_primary).bg(row_bg)
                    } else {
                        Style::default().fg(theme.fg_muted).bg(row_bg)
                    };
                    let text_style = if pl.is_match {
                        Style::default().fg(theme.fg_primary).bg(row_bg)
                    } else {
                        Style::default().fg(theme.fg_secondary).bg(row_bg)
                    };
                    let mut spans: Vec<Span<'static>> = vec![
                        Span::styled(" ".to_string(), Style::default().bg(row_bg)),
                        Span::styled(ind.to_string(), ind_style),
                        Span::styled(num_str, num_style),
                    ];
                    let text_w = pw.saturating_sub(prefix_w);
                    if text_w > 0 {
                        push_highlighted_truncated_spans(
                            &mut spans,
                            &pl.text,
                            pl.match_byte_range,
                            text_w,
                            text_style,
                            match_style,
                        );
                    }
                    let final_spans = truncate_spans_to_width(spans, pw);
                    frame.render_widget(Paragraph::new(Line::from(final_spans)), row_rect);
                }
            }
        } else if gs.total_hits > 0 {
            frame.render_widget(
                Paragraph::new(truncate_to_width(" Preview unavailable", pw)).style(muted),
                Rect::new(p_rect.x, p_rect.y, p_rect.width, 1),
            );
        }
    }
}

fn render_picker_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    picker: &PickerModalFrame,
    theme: &Theme,
) {
    if area.width < 12 || area.height < 5 {
        return;
    }

    use vix_core::picker::PickerKind;

    let modal_w = (area.width * 3 / 4).clamp(30, 80).min(area.width);
    let modal_h = (area.height * 2 / 3).clamp(8, 22).min(area.height);
    let modal_x = area.x + (area.width.saturating_sub(modal_w)) / 2;
    let modal_y = area.y + (area.height.saturating_sub(modal_h)) / 2;
    let modal_rect = Rect::new(modal_x, modal_y, modal_w, modal_h);

    dim_backdrop(frame.buffer_mut(), area, theme);
    frame.render_widget(ratatui::widgets::Clear, modal_rect);
    fill_rect(
        frame.buffer_mut(),
        modal_rect,
        Style::default().bg(theme.bg_elevated).fg(theme.fg_primary),
    );

    let pad_x = if modal_rect.width >= 24 {
        2u16
    } else if modal_rect.width >= 14 {
        1u16
    } else {
        0u16
    };
    let pad_y = u16::from(modal_rect.height >= 8);
    let inner = Rect::new(
        modal_rect.x + pad_x,
        modal_rect.y + pad_y,
        modal_rect.width.saturating_sub(pad_x * 2),
        modal_rect.height.saturating_sub(pad_y * 2),
    );
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let title_str = match picker.kind {
        PickerKind::Files => "Find Files".to_string(),
        PickerKind::Buffers => {
            let filter_tag = match picker.buffer_filter {
                vix_core::PickerBufferFilter::All => "All",
                vix_core::PickerBufferFilter::Files => "Files",
                vix_core::PickerBufferFilter::Agents => "Agents",
                vix_core::PickerBufferFilter::Terminals => "Terms",
            };
            format!("Buffers [{filter_tag} · Tab:filter]")
        }
        PickerKind::Themes => "Themes".to_string(),
        PickerKind::Languages => "Language / Syntax".to_string(),
        PickerKind::Workspaces => "Workspaces".to_string(),
    };

    render_modal_header(
        frame,
        Rect::new(inner.x, inner.y, inner.width, 1),
        vec![
            Span::styled(
                title_str,
                Style::default()
                    .fg(theme.fg_primary)
                    .bg(theme.bg_elevated)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" ({}/{})", picker.filtered_count, picker.total_count),
                Style::default().fg(theme.fg_muted).bg(theme.bg_elevated),
            ),
        ],
        "esc",
        theme.bg_elevated,
        theme,
    );

    if inner.height <= 1 {
        return;
    }

    let input_y = inner.y + 1;
    let input_rect = Rect::new(inner.x, input_y, inner.width, 1);
    fill_rect(
        frame.buffer_mut(),
        input_rect,
        Style::default().bg(theme.bg_surface0).fg(theme.fg_primary),
    );
    let prefix = if inner.width >= 10 { "  > " } else { "> " };
    let prefix_w = unicode_width::UnicodeWidthStr::width(prefix);
    if (inner.width as usize) > prefix_w {
        let avail_w = (inner.width as usize).saturating_sub(prefix_w + 1);
        let (disp_query, _) = tail_window_to_width(&picker.query, avail_w);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    prefix.to_string(),
                    Style::default()
                        .fg(theme.normal_accent)
                        .bg(theme.bg_surface0)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    disp_query,
                    Style::default().fg(theme.fg_primary).bg(theme.bg_surface0),
                ),
            ])),
            input_rect,
        );
    } else {
        frame.render_widget(
            Paragraph::new(Span::styled(
                truncate_to_width(">", inner.width as usize),
                Style::default()
                    .fg(theme.normal_accent)
                    .bg(theme.bg_surface0)
                    .add_modifier(Modifier::BOLD),
            )),
            input_rect,
        );
    }

    let has_footer = inner.height >= 4;
    if has_footer {
        let hints: &[(&str, &str)] = match picker.kind {
            PickerKind::Files => &[
                ("↵", "open"),
                ("ctrl+v", "vsplit"),
                ("ctrl+s", "split"),
                ("esc", "cancel"),
            ],
            PickerKind::Buffers => &[
                ("↵", "switch"),
                ("tab", "filter"),
                ("ctrl+v", "vsplit"),
                ("ctrl+s", "split"),
                ("esc", "cancel"),
            ],
            PickerKind::Themes => &[
                ("↵", "apply"),
                ("ctrl+s", "save to ~/.vixrc"),
                ("esc", "cancel"),
            ],
            PickerKind::Languages => &[("↵", "apply"), ("esc", "cancel")],
            PickerKind::Workspaces => &[("↵", "switch"), ("esc", "cancel")],
        };
        let footer_spans =
            build_modal_footer_spans(hints, theme.bg_elevated, theme, inner.width as usize);
        frame.render_widget(
            Paragraph::new(Line::from(footer_spans)),
            Rect::new(inner.x, inner.bottom() - 1, inner.width, 1),
        );
    }

    let gap_top = u16::from(inner.height >= 6);
    let list_y = inner.y + 2 + gap_top;
    let list_end = if has_footer {
        inner.bottom() - 1
    } else {
        inner.bottom()
    };
    if list_y >= list_end {
        return;
    }

    let full_list_rect = Rect::new(inner.x, list_y, inner.width, list_end - list_y);
    let split_preview = picker.kind == PickerKind::Workspaces && inner.width >= 68;
    let (list_rect, preview_rect) = if split_preview {
        let left_w = (inner.width * 58 / 100).max(20);
        let div_x = inner.x + left_w;
        let right_x = div_x + 1;
        let right_w = inner.right().saturating_sub(right_x);
        if right_w >= 12 {
            let div_style = Style::default()
                .fg(theme.border_subtle)
                .bg(theme.bg_elevated);
            for y in full_list_rect.y..full_list_rect.bottom() {
                if let Some(cell) = frame.buffer_mut().cell_mut((div_x, y)) {
                    cell.set_symbol("▏").set_style(div_style);
                }
            }
            (
                Rect::new(
                    full_list_rect.x,
                    full_list_rect.y,
                    left_w,
                    full_list_rect.height,
                ),
                Some(Rect::new(
                    right_x,
                    full_list_rect.y,
                    right_w,
                    full_list_rect.height,
                )),
            )
        } else {
            (full_list_rect, None)
        }
    } else {
        (full_list_rect, None)
    };
    let visible_items = list_rect.height as usize;

    for (i, item) in picker.rows.iter().take(visible_items).enumerate() {
        let y = list_rect.y + i as u16;
        let row_rect = Rect::new(list_rect.x, y, list_rect.width, 1);
        let is_selected = item.is_selected;
        let row_bg = if is_selected {
            theme.selection_bg
        } else {
            theme.bg_elevated
        };
        if is_selected {
            fill_rect(
                frame.buffer_mut(),
                row_rect,
                Style::default().bg(row_bg).fg(theme.fg_primary),
            );
        }

        let bar = if is_selected { "▎ " } else { "  " };
        let bar_style = if is_selected {
            Style::default()
                .fg(theme.normal_accent)
                .bg(row_bg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.fg_muted).bg(row_bg)
        };
        let base_fg = if is_selected {
            theme.fg_primary
        } else {
            theme.fg_secondary
        };

        let mut spans = vec![Span::styled(bar.to_string(), bar_style)];
        if !item.badge.is_empty() {
            spans.push(Span::styled(
                format!("{} ", item.badge),
                Style::default().fg(theme.fg_muted).bg(row_bg),
            ));
        }

        let match_style = Style::default()
            .fg(theme.command_accent)
            .bg(row_bg)
            .add_modifier(Modifier::BOLD);
        let normal_style = Style::default().fg(base_fg).bg(row_bg);
        let mut char_idx = 0usize;
        let mut run_buf = String::new();
        let mut run_matched: Option<bool> = None;
        for (_, _, _, cluster) in iter_display_clusters(&item.label) {
            let cluster_chars = cluster.chars().count();
            let is_matched =
                (char_idx..(char_idx + cluster_chars)).any(|ci| item.matched_indices.contains(&ci));
            char_idx += cluster_chars;
            if run_matched == Some(is_matched) {
                run_buf.push_str(cluster);
            } else {
                if let Some(prev_matched) = run_matched
                    && !run_buf.is_empty()
                {
                    spans.push(Span::styled(
                        std::mem::take(&mut run_buf),
                        if prev_matched {
                            match_style
                        } else {
                            normal_style
                        },
                    ));
                }
                run_buf.push_str(cluster);
                run_matched = Some(is_matched);
            }
        }
        if let Some(prev_matched) = run_matched
            && !run_buf.is_empty()
        {
            spans.push(Span::styled(
                run_buf,
                if prev_matched {
                    match_style
                } else {
                    normal_style
                },
            ));
        }

        let clipped = truncate_spans_to_width(spans, list_rect.width as usize);
        frame.render_widget(Paragraph::new(Line::from(clipped)), row_rect);
    }

    if let Some(prev) = preview_rect
        && !picker.workspace_preview_lines.is_empty()
    {
        let pad = u16::from(prev.width >= 16);
        let text_x = prev.x + pad;
        let text_w = prev.width.saturating_sub(pad);
        if text_w > 0 {
            for (row_idx, clean) in picker.workspace_preview_lines.iter().enumerate() {
                let y = prev.y + row_idx as u16;
                if y >= prev.bottom() {
                    break;
                }
                let line_spans = if let Some((k, v)) = clean.split_once(':') {
                    vec![
                        Span::styled(
                            format!("{k}:"),
                            Style::default().fg(theme.fg_muted).bg(theme.bg_elevated),
                        ),
                        Span::styled(
                            v.to_string(),
                            Style::default().fg(theme.fg_primary).bg(theme.bg_elevated),
                        ),
                    ]
                } else {
                    vec![Span::styled(
                        clean.clone(),
                        Style::default()
                            .fg(theme.fg_secondary)
                            .bg(theme.bg_elevated),
                    )]
                };
                let clipped = truncate_spans_to_width(line_spans, text_w as usize);
                frame.render_widget(
                    Paragraph::new(Line::from(clipped)),
                    Rect::new(text_x, y, text_w, 1),
                );
            }
        }
    }
}

fn tabline_style_to_ratatui(style: TablineStyle, theme: &Theme) -> Style {
    let bg = match style.bg {
        TablineBg::Crust => theme.bg_crust,
        TablineBg::Base => theme.bg_base,
    };
    let fg = match style.fg {
        TablineFg::Primary => theme.fg_primary,
        TablineFg::Secondary => theme.fg_secondary,
        TablineFg::Muted => theme.fg_muted,
        TablineFg::NormalAccent => theme.normal_accent,
        TablineFg::CommandAccent => theme.command_accent,
        TablineFg::TerminalAccent => theme.terminal_accent,
        TablineFg::AgentsAccent => theme.agents_accent,
        TablineFg::ErrorFg => theme.error_fg,
        TablineFg::DiffAddFg => theme.diff_add_fg,
        TablineFg::Icon(role) => crate::icons::icon_role_color(role, theme),
    };
    let mut out = Style::default().bg(bg).fg(fg);
    if style.bold {
        out = out.add_modifier(Modifier::BOLD);
    }
    if style.italic {
        out = out.add_modifier(Modifier::ITALIC);
    }
    out
}

pub fn compute_tabline_hit_layout(
    state: &AppState,
    _theme: &Theme,
    tab_rect: Rect,
) -> TablineHitLayout {
    compute_tabline_hit_layout_rect(state, to_layout_rect(tab_rect))
}

fn render_tabline(frame: &mut Frame<'_>, tab_rect: Rect, plan: &TablinePlan, theme: &Theme) {
    if tab_rect.width == 0 || tab_rect.height == 0 {
        return;
    }

    let crust_muted = Style::default().bg(theme.bg_crust).fg(theme.fg_muted);
    fill_rect(frame.buffer_mut(), tab_rect, crust_muted);

    let spans: Vec<Span<'static>> = plan
        .spans
        .iter()
        .map(|sp| Span::styled(sp.text.clone(), tabline_style_to_ratatui(sp.style, theme)))
        .collect();
    frame.render_widget(Paragraph::new(Line::from(spans)), tab_rect);
}

fn push_segment_with_match_paren(
    spans: &mut Vec<Span<'static>>,
    seg: &vix_core::StyledSegment,
    seg_x: usize,
    targets: &[usize],
    base_style: Style,
    match_paren_style: Style,
) {
    if seg.highlight.is_some() || targets.is_empty() {
        if base_style == Style::default() {
            spans.push(Span::raw(seg.text.clone()));
        } else {
            spans.push(Span::styled(seg.text.clone(), base_style));
        }
        return;
    }

    let seg_w = unicode_width::UnicodeWidthStr::width(seg.text.as_str());
    if !targets.iter().any(|&tx| tx >= seg_x && tx < seg_x + seg_w) {
        if base_style == Style::default() {
            spans.push(Span::raw(seg.text.clone()));
        } else {
            spans.push(Span::styled(seg.text.clone(), base_style));
        }
        return;
    }

    let mut last_split = 0usize;
    for (byte_idx, ch) in seg.text.char_indices() {
        if !matches!(ch, '(' | ')' | '[' | ']' | '{' | '}') {
            continue;
        }
        let cell_x = seg_x + unicode_width::UnicodeWidthStr::width(&seg.text[..byte_idx]);
        if targets.contains(&cell_x) {
            if byte_idx > last_split {
                let before = seg.text[last_split..byte_idx].to_string();
                if base_style == Style::default() {
                    spans.push(Span::raw(before));
                } else {
                    spans.push(Span::styled(before, base_style));
                }
            }
            let end_idx = byte_idx + ch.len_utf8();
            spans.push(Span::styled(
                seg.text[byte_idx..end_idx].to_string(),
                match_paren_style,
            ));
            last_split = end_idx;
        }
    }

    if last_split < seg.text.len() {
        let rest = seg.text[last_split..].to_string();
        if base_style == Style::default() {
            spans.push(Span::raw(rest));
        } else {
            spans.push(Span::styled(rest, base_style));
        }
    }
}

fn render_git_diff_body(frame: &mut Frame<'_>, diff: &GitDiffFrame, ui_mode: Mode, theme: &Theme) {
    if let Some(ref hdr) = diff.header {
        render_pane_header(frame, hdr, ui_mode, theme);
    }
    let inner = from_layout_rect(diff.inner_rect);
    if let Some(ref msg) = diff.empty_message {
        let msg_w = unicode_width::UnicodeWidthStr::width(msg.as_str()) as u16;
        if inner.width >= msg_w && inner.height >= 1 {
            let r = Rect::new(
                inner.x + (inner.width - msg_w) / 2,
                inner.y + inner.height / 2,
                msg_w,
                1,
            );
            frame.render_widget(
                Paragraph::new(Span::styled(
                    msg.clone(),
                    Style::default().fg(theme.fg_muted).bg(theme.bg_base),
                )),
                r,
            );
        }
        return;
    }

    if inner.width == 0 || inner.height == 0 {
        return;
    }

    use vix_core::DiffLineKind;
    let viewport_h = inner.height as usize;
    let max_w = inner.width as usize;
    let mut y_offset = 0usize;

    for row in &diff.rows {
        if y_offset >= viewport_h {
            break;
        }
        let is_cursor = row.is_cursor;
        let row_bg = if is_cursor {
            theme.selection_bg
        } else {
            theme.bg_base
        };
        let style = Style::default().bg(row_bg);

        match &row.kind {
            GitDiffRowKindFrame::FileHeader {
                path,
                additions,
                deletions,
                section_label,
            } => {
                let row_rect = Rect::new(inner.x, inner.y + y_offset as u16, inner.width, 1);
                let title = format!(" ━━ {path} (+{additions} -{deletions}) [{section_label}] ");
                let title_w = unicode_width::UnicodeWidthStr::width(title.as_str());
                let fill = "━".repeat(max_w.saturating_sub(title_w));
                let display_full = truncate_to_width(&format!("{title}{fill}"), max_w);
                frame.render_widget(
                    Paragraph::new(display_full)
                        .style(style.fg(theme.normal_accent).add_modifier(Modifier::BOLD)),
                    row_rect,
                );
                y_offset += 1;
            }
            GitDiffRowKindFrame::HunkHeader { header } => {
                let row_rect = Rect::new(inner.x, inner.y + y_offset as u16, inner.width, 1);
                frame.render_widget(
                    Paragraph::new(header.as_str()).style(style.fg(theme.diff_hunk_fg)),
                    row_rect,
                );
                y_offset += 1;
            }
            GitDiffRowKindFrame::Line {
                kind,
                old_line,
                new_line,
                display_text,
            } => {
                let row_rect = Rect::new(inner.x, inner.y + y_offset as u16, inner.width, 1);
                let old_s = old_line.map(|n| n.to_string()).unwrap_or_default();
                let new_s = new_line.map(|n| n.to_string()).unwrap_or_default();
                let sign = match kind {
                    DiffLineKind::Added => "+",
                    DiffLineKind::Removed => "-",
                    _ => " ",
                };
                let gutter = format!("{old_s:>4} {new_s:>4}  {sign} ");
                let fg = match kind {
                    DiffLineKind::Added => theme.diff_add_fg,
                    DiffLineKind::Removed => theme.diff_del_fg,
                    _ => theme.fg_secondary,
                };
                let bg = if is_cursor {
                    theme.selection_bg
                } else {
                    match kind {
                        DiffLineKind::Added => theme.diff_add_bg,
                        DiffLineKind::Removed => theme.diff_del_bg,
                        _ => theme.bg_base,
                    }
                };
                let line_style = Style::default().fg(fg).bg(bg);
                fill_rect(frame.buffer_mut(), row_rect, Style::default().bg(bg));
                let spans = truncate_spans_to_width(
                    vec![
                        Span::styled(gutter, Style::default().fg(theme.gutter_fg).bg(row_bg)),
                        Span::styled(display_text.clone(), line_style),
                    ],
                    max_w,
                );
                frame.render_widget(Paragraph::new(Line::from(spans)), row_rect);
                y_offset += 1;
            }
            GitDiffRowKindFrame::Comment {
                resolved,
                wrapped_lines,
            } => {
                let (bg, fg) = if *resolved {
                    (theme.comment_resolved_bg, theme.comment_resolved_fg)
                } else {
                    (theme.comment_open_bg, theme.comment_open_fg)
                };
                let mut row_style = Style::default().bg(bg).fg(fg);
                if is_cursor {
                    row_style = row_style
                        .add_modifier(Modifier::BOLD)
                        .bg(theme.selection_bg);
                }
                for line_text in wrapped_lines {
                    if y_offset >= viewport_h {
                        break;
                    }
                    let row_rect = Rect::new(inner.x, inner.y + y_offset as u16, inner.width, 1);
                    fill_rect(frame.buffer_mut(), row_rect, row_style);
                    frame.render_widget(
                        Paragraph::new(Span::styled(line_text.as_str(), row_style)),
                        row_rect,
                    );
                    y_offset += 1;
                }
            }
            GitDiffRowKindFrame::Blank => {
                let row_rect = Rect::new(inner.x, inner.y + y_offset as u16, inner.width, 1);
                fill_rect(frame.buffer_mut(), row_rect, style);
                y_offset += 1;
            }
        }
    }
}

fn render_split_dividers(
    frame: &mut Frame<'_>,
    dividers: &[(vix_core::SplitAxis, vix_core::LayoutRect)],
    theme: &Theme,
) {
    let div_style = Style::default().fg(theme.border_subtle).bg(theme.bg_base);
    for &(axis, dr) in dividers {
        if axis == vix_core::SplitAxis::Vertical && dr.width > 0 && dr.height > 0 {
            let buf = frame.buffer_mut();
            let x_end = dr.x.saturating_add(dr.width).min(buf.area.right());
            let y_end = dr.y.saturating_add(dr.height).min(buf.area.bottom());
            for y in dr.y.max(buf.area.y)..y_end {
                for x in dr.x.max(buf.area.x)..x_end {
                    if let Some(cell) = buf.cell_mut((x, y)) {
                        cell.reset();
                        cell.set_symbol("▏");
                        cell.set_style(div_style);
                    }
                }
            }
        }
    }
}

fn render_editor_pane(
    frame: &mut Frame<'_>,
    is_active: bool,
    ed: &EditorPaneFrame,
    ui_mode: Mode,
    theme: &Theme,
) {
    if let Some(ref hdr) = ed.header {
        render_pane_header(frame, hdr, ui_mode, theme);
    }

    let inner = PaneInnerLayout::from(ed.inner);
    let match_paren_style = theme.match_paren_style();
    let use_diag_dot = ed.use_diag_dot;

    let mut curr_sub_row = 0usize;
    for i in 0..inner.text.height {
        let y = inner.text.y + i;

        if let Some(row) = ed.visual_rows.get(i as usize) {
            if ed.wrap {
                if row.is_first_row {
                    curr_sub_row = 0;
                } else if i == 0 {
                    curr_sub_row = ed.top_row_offset;
                } else {
                    curr_sub_row += 1;
                }
            }

            let is_cursor_line = ed.show_cursorline && row.line_idx == ed.cursor_line;
            let is_preview_hl = ed.preview_highlight_line == Some(row.line_idx);
            let row_bg = if is_cursor_line {
                theme.cursorline_bg
            } else if is_preview_hl {
                theme.bg_surface0
            } else {
                theme.bg_base
            };
            if (is_cursor_line || is_preview_hl) && inner.content.width > 0 {
                fill_rect(
                    frame.buffer_mut(),
                    Rect::new(inner.content.x, y, inner.content.width, 1),
                    Style::default().bg(row_bg).fg(theme.fg_primary),
                );
            }

            if inner.gutter.width > 0 {
                let gutter_rect = Rect::new(inner.gutter.x, y, inner.gutter.width, 1);

                let mut diag_char = " ";
                let mut diag_style = Style::default().bg(row_bg).fg(theme.gutter_fg);

                if row.is_first_row
                    && let Ok(pos) = ed
                        .line_severities
                        .binary_search_by_key(&row.line_idx, |&(l, _)| l)
                {
                    match ed.line_severities[pos].1 {
                        vix_core::lsp::protocol::DiagnosticSeverity::Error => {
                            diag_char = if use_diag_dot { "•" } else { "E" };
                            diag_style = Style::default()
                                .bg(row_bg)
                                .fg(theme.diag_error_fg)
                                .add_modifier(Modifier::BOLD);
                        }
                        vix_core::lsp::protocol::DiagnosticSeverity::Warning => {
                            diag_char = if use_diag_dot { "•" } else { "W" };
                            diag_style = Style::default()
                                .bg(row_bg)
                                .fg(theme.diag_warn_fg)
                                .add_modifier(Modifier::BOLD);
                        }
                        vix_core::lsp::protocol::DiagnosticSeverity::Information => {
                            diag_char = if use_diag_dot { "•" } else { "I" };
                            diag_style = Style::default()
                                .bg(row_bg)
                                .fg(theme.diag_info_fg)
                                .add_modifier(Modifier::BOLD);
                        }
                        vix_core::lsp::protocol::DiagnosticSeverity::Hint => {
                            diag_char = if use_diag_dot { "•" } else { "H" };
                            diag_style = Style::default()
                                .bg(row_bg)
                                .fg(theme.diag_hint_fg)
                                .add_modifier(Modifier::BOLD);
                        }
                    }
                }

                if row.is_first_row {
                    let line_idx = row.line_idx;
                    let is_active_line = is_active && line_idx == ed.cursor_line;
                    let base_style = if is_active_line {
                        Style::default()
                            .fg(theme.fg_primary)
                            .bg(row_bg)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(theme.gutter_fg).bg(row_bg)
                    };
                    let gutter_num = if ed.relative_number && !is_active_line {
                        format!(
                            "{:>w$}",
                            line_idx.abs_diff(ed.cursor_line),
                            w = inner.gutter_digits
                        )
                    } else {
                        format!("{:>w$}", line_idx + 1, w = inner.gutter_digits)
                    };

                    let gutter_spans = truncate_spans_to_width(
                        vec![
                            Span::styled(diag_char.to_string(), diag_style),
                            Span::styled(format!("{gutter_num}  "), base_style),
                        ],
                        inner.gutter.width as usize,
                    );
                    frame.render_widget(Paragraph::new(Line::from(gutter_spans)), gutter_rect);
                } else {
                    let gutter_text = truncate_to_width(
                        &format!(" {:>w$}  ", "", w = inner.gutter_digits),
                        inner.gutter.width as usize,
                    );
                    frame.render_widget(
                        Paragraph::new(gutter_text)
                            .style(Style::default().fg(theme.gutter_fg).bg(row_bg)),
                        gutter_rect,
                    );
                }
            }

            if inner.text.width > 0 {
                let text_rect = Rect::new(inner.text.x, y, inner.text.width, 1);
                let mut row_targets = [0usize; 2];
                let mut row_target_len = 0usize;
                for target in ed.bracket_targets.iter().flatten() {
                    if target.0 == row.line_idx && (!ed.wrap || target.1 == curr_sub_row) {
                        row_targets[row_target_len] = target.2;
                        row_target_len += 1;
                    }
                }
                let targets = &row_targets[..row_target_len];
                let mut spans: Vec<Span<'static>> =
                    Vec::with_capacity(row.segments.len() + row_target_len * 2);
                let mut seg_x = 0usize;
                for seg in &row.segments {
                    let mut base_style = theme.segment_style(seg.syntax, seg.highlight);
                    if seg.syntax.is_none()
                        && seg.highlight != Some(vix_core::HighlightKind::SearchCurrent)
                    {
                        base_style = base_style.fg(theme.fg_primary);
                    }
                    if seg.highlight.is_none() {
                        base_style = base_style.bg(row_bg);
                    }
                    if targets.is_empty() {
                        spans.push(Span::styled(seg.text.clone(), base_style));
                    } else {
                        push_segment_with_match_paren(
                            &mut spans,
                            seg,
                            seg_x,
                            targets,
                            base_style,
                            match_paren_style,
                        );
                        seg_x += unicode_width::UnicodeWidthStr::width(seg.text.as_str());
                    }
                }
                frame.render_widget(Paragraph::new(Line::from(spans)), text_rect);
            }
        } else if inner.gutter.width > 0 {
            let gutter_rect = Rect::new(inner.gutter.x, y, inner.gutter.width, 1);
            let tilde = truncate_to_width(" ~", inner.gutter.width as usize);
            frame.render_widget(
                Paragraph::new(tilde).style(Style::default().fg(theme.gutter_fg).bg(theme.bg_base)),
                gutter_rect,
            );
        }
    }

    if let Some(ref welcome) = ed.welcome
        && inner.text.width >= 28
        && inner.text.height >= 7
    {
        let w = 62u16.min(inner.text.width);
        let recent = &welcome.recent_workspaces;
        let max_recent_rows = if !recent.is_empty() && inner.text.height >= 9 {
            (inner.text.height.saturating_sub(8) as usize)
                .min(recent.len())
                .min(5)
        } else {
            0
        };
        let extra_h = if max_recent_rows > 0 {
            (max_recent_rows as u16) + 2
        } else {
            0
        };
        let h = (6u16 + extra_h).min(inner.text.height);
        let start_x = inner.text.x + (inner.text.width.saturating_sub(w)) / 2;
        let start_y = inner.text.y + (inner.text.height.saturating_sub(h)) / 2;
        let max_welcome_w = w as usize;

        let hdr_spans = truncate_spans_to_width(
            vec![
                Span::styled(
                    "vix".to_string(),
                    Style::default()
                        .fg(theme.fg_primary)
                        .bg(theme.bg_base)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  vi express · v{}", welcome.version),
                    Style::default().fg(theme.fg_muted).bg(theme.bg_base),
                ),
            ],
            max_welcome_w,
        );
        frame.render_widget(
            Paragraph::new(Line::from(hdr_spans)),
            Rect::new(start_x, start_y, w, 1),
        );

        if h >= 4 {
            let card_rect = Rect::new(start_x, start_y + 2, w, 2);
            fill_rect(
                frame.buffer_mut(),
                card_rect,
                Style::default().bg(theme.bg_mantle).fg(theme.fg_secondary),
            );
            let card_row0 = truncate_spans_to_width(
                vec![
                    Span::styled(
                        "▎ ".to_string(),
                        Style::default()
                            .fg(theme.normal_accent)
                            .bg(theme.bg_mantle)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        welcome.context_label.clone(),
                        Style::default().fg(theme.fg_secondary).bg(theme.bg_mantle),
                    ),
                ],
                max_welcome_w,
            );
            let mut card_row1_spans = vec![Span::styled(
                "▎".to_string(),
                Style::default()
                    .fg(theme.normal_accent)
                    .bg(theme.bg_mantle)
                    .add_modifier(Modifier::BOLD),
            )];
            card_row1_spans.extend(build_two_tone_hint_spans(
                &[
                    (":e <file>", "open"),
                    ("i", "insert"),
                    (":help", "docs"),
                    (":q", "quit"),
                ],
                theme.bg_mantle,
                theme,
                max_welcome_w.saturating_sub(1),
            ));
            frame.render_widget(
                Paragraph::new(Line::from(card_row0)),
                Rect::new(start_x, start_y + 2, w, 1),
            );
            frame.render_widget(
                Paragraph::new(Line::from(truncate_spans_to_width(
                    card_row1_spans,
                    max_welcome_w,
                ))),
                Rect::new(start_x, start_y + 3, w, 1),
            );
        }

        let mut footer_offset = 5u16;
        if max_recent_rows > 0 {
            let section_y = start_y + 5;
            if section_y < start_y + h {
                frame.render_widget(
                    Paragraph::new(Span::styled(
                        "recent workspaces".to_string(),
                        Style::default().fg(theme.fg_muted).bg(theme.bg_base),
                    )),
                    Rect::new(start_x, section_y, w, 1),
                );
            }
            let dot = if welcome.use_ascii_dot { "*" } else { "•" };
            for (idx, entry) in recent.iter().take(max_recent_rows).enumerate() {
                let row_y = section_y + 1 + idx as u16;
                if row_y >= start_y + h {
                    break;
                }
                let mut spans = vec![
                    Span::styled(
                        format!("{}  ", idx + 1),
                        Style::default()
                            .fg(theme.normal_accent)
                            .bg(theme.bg_base)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        sanitize_single_line(&entry.name),
                        Style::default().fg(theme.fg_primary).bg(theme.bg_base),
                    ),
                    Span::styled(
                        format!("   {}", sanitize_single_line(&entry.short_path)),
                        Style::default().fg(theme.fg_muted).bg(theme.bg_base),
                    ),
                ];
                if let Some(branch) = entry.branch_hint.as_deref()
                    && !branch.is_empty()
                {
                    spans.push(Span::styled(
                        format!("   {}", sanitize_single_line(branch)),
                        Style::default().fg(theme.fg_secondary).bg(theme.bg_base),
                    ));
                }
                if entry.waiting_count > 0 {
                    spans.push(Span::styled(
                        format!("  {dot}"),
                        Style::default()
                            .fg(theme.command_accent)
                            .bg(theme.bg_base)
                            .add_modifier(Modifier::BOLD),
                    ));
                    spans.push(Span::styled(
                        format!(" {} waiting", entry.waiting_count),
                        Style::default().fg(theme.fg_secondary).bg(theme.bg_base),
                    ));
                }
                let clipped = truncate_spans_to_width(spans, max_welcome_w);
                frame.render_widget(
                    Paragraph::new(Line::from(clipped)),
                    Rect::new(start_x, row_y, w, 1),
                );
            }
            footer_offset = 5 + extra_h;
        }

        if h > footer_offset {
            let footer_hints = build_two_tone_hint_spans(
                &[
                    ("spc ff", "files"),
                    ("spc fg", "grep"),
                    ("spc fw", "workspaces"),
                    ("spc a", "inbox"),
                ],
                theme.bg_base,
                theme,
                max_welcome_w,
            );
            frame.render_widget(
                Paragraph::new(Line::from(footer_hints)),
                Rect::new(start_x, start_y + footer_offset, w, 1),
            );
        }
    }
}

fn render_sidebar(
    frame: &mut Frame<'_>,
    sb: &SidebarFrame,
    transparent_bg: bool,
    icon_style: &str,
    theme: &Theme,
) {
    let sl = SidebarLayout::from(sb.layout);
    let exp_rect = sl.full;
    if exp_rect.width == 0 || exp_rect.height == 0 {
        return;
    }

    fill_rect(
        frame.buffer_mut(),
        exp_rect,
        Style::default().bg(theme.bg_mantle).fg(theme.fg_secondary),
    );

    if let Some(div_rect) = sl.divider {
        let div_style = Style::default().fg(theme.border_subtle).bg(theme.bg_mantle);
        let buf = frame.buffer_mut();
        let x_end = div_rect.right().min(buf.area.right());
        let y_end = div_rect.bottom().min(buf.area.bottom());
        for y in div_rect.y.max(buf.area.y)..y_end {
            for x in div_rect.x.max(buf.area.x)..x_end {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.reset();
                    cell.set_symbol("▏");
                    cell.set_style(div_style);
                }
            }
        }
    }

    let active_tab = sb.active_tab;

    if let Some(tabs_rect) = sl.tabs_row
        && tabs_rect.width > 0
    {
        let tabs_pad = u16::from(!transparent_bg && tabs_rect.width >= 4);
        let tabs_draw_rect = Rect::new(
            tabs_rect.x,
            tabs_rect.y,
            tabs_rect.width.saturating_sub(tabs_pad),
            tabs_rect.height,
        );
        let tab_style = |is_active: bool| {
            if is_active {
                Style::default()
                    .bg(theme.bg_surface0)
                    .fg(theme.fg_primary)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().bg(theme.bg_mantle).fg(theme.fg_muted)
            }
        };
        let sep_style = Style::default().bg(theme.bg_mantle).fg(theme.fg_muted);
        let inbox_active = active_tab == vix_core::SidebarKind::Agents;
        let inbox_bg = if inbox_active {
            theme.bg_surface0
        } else {
            theme.bg_mantle
        };

        let mut tab_spans = vec![Span::styled(SIDEBAR_TAB_LEADING.to_string(), sep_style)];
        for (idx, &(kind, label)) in SIDEBAR_TABS.iter().enumerate() {
            if idx > 0 {
                tab_spans.push(Span::styled(SIDEBAR_TAB_SEP.to_string(), sep_style));
            }
            tab_spans.push(Span::styled(
                label.to_string(),
                tab_style(active_tab == kind),
            ));
        }
        if sb.any_attention {
            let dot = if icon_style == "ascii" { "*" } else { "•" };
            tab_spans.push(Span::styled(
                format!(" {dot}"),
                Style::default()
                    .bg(inbox_bg)
                    .fg(theme.command_accent)
                    .add_modifier(Modifier::BOLD),
            ));
        }

        frame.render_widget(
            Paragraph::new(Line::from(truncate_spans_to_width(
                tab_spans,
                tabs_draw_rect.width as usize,
            ))),
            tabs_draw_rect,
        );
    }

    let right_pad = u16::from(!transparent_bg && sl.body.width >= 4);

    if let Some(ref sub_hdr) = sb.sub_header
        && let Some(f_rect) = sl.filter_row
        && f_rect.width > 0
        && f_rect.height > 0
    {
        let draw_w = f_rect.width.saturating_sub(right_pad);
        if draw_w > 0 {
            let draw_rect = Rect::new(f_rect.x, f_rect.y, draw_w, f_rect.height);
            match sub_hdr {
                SidebarSubHeaderFrame::Filter {
                    editing,
                    window_text,
                    ..
                } => {
                    fill_rect(
                        frame.buffer_mut(),
                        draw_rect,
                        Style::default().bg(theme.bg_mantle).fg(theme.fg_primary),
                    );
                    let prefix_fg = if *editing {
                        theme.command_accent
                    } else {
                        theme.fg_muted
                    };
                    let query_fg = if *editing {
                        theme.fg_primary
                    } else {
                        theme.fg_secondary
                    };
                    let mut prefix_style = Style::default().fg(prefix_fg).bg(theme.bg_mantle);
                    if *editing {
                        prefix_style = prefix_style.add_modifier(Modifier::BOLD);
                    }
                    let spans = truncate_spans_to_width(
                        vec![
                            Span::styled("  / ".to_string(), prefix_style),
                            Span::styled(
                                window_text.clone(),
                                Style::default().fg(query_fg).bg(theme.bg_mantle),
                            ),
                        ],
                        draw_w as usize,
                    );
                    frame.render_widget(Paragraph::new(Line::from(spans)), draw_rect);
                }
                SidebarSubHeaderFrame::Label(sub) => {
                    frame.render_widget(
                        Paragraph::new(Span::styled(
                            truncate_to_width(sub, draw_rect.width as usize),
                            Style::default().fg(theme.fg_muted).bg(theme.bg_mantle),
                        )),
                        draw_rect,
                    );
                }
            }
        }
    }

    let inner_rect = Rect::new(
        sl.body.x,
        sl.body.y,
        sl.body.width.saturating_sub(right_pad),
        sl.body.height,
    );
    if inner_rect.width > 0 && inner_rect.height > 0 {
        match &sb.body {
            SidebarBodyFrame::Git { focused, body } => {
                let sidebar_focused = *focused;
                let max_w = inner_rect.width as usize;
                let mut lines = Vec::new();

                match body {
                    GitSidebarBodyFrame::Commits { empty, rows } => {
                        if *empty {
                            lines.push(Line::from(Span::styled(
                                truncate_to_width("  no commits yet", max_w),
                                Style::default().fg(theme.fg_muted).bg(theme.bg_mantle),
                            )));
                        } else {
                            for commit in rows.iter().take(inner_rect.height as usize) {
                                let is_selected = commit.is_selected;
                                let row_bg = if is_selected {
                                    theme.bg_surface0
                                } else {
                                    theme.bg_mantle
                                };
                                let mut style = Style::default().bg(row_bg).fg(if is_selected {
                                    theme.fg_primary
                                } else {
                                    theme.fg_secondary
                                });
                                if is_selected && sidebar_focused {
                                    style = style.add_modifier(Modifier::BOLD);
                                }
                                let bar = if is_selected { "▎ " } else { "  " };
                                let bar_fg = if is_selected && sidebar_focused {
                                    theme.border_focus
                                } else {
                                    theme.fg_muted
                                };
                                let sha_part = format!("{} ", commit.short_sha);
                                let used_prefix =
                                    2 + unicode_width::UnicodeWidthStr::width(sha_part.as_str());
                                let mut spans = vec![
                                    Span::styled(
                                        bar.to_string(),
                                        Style::default().fg(bar_fg).bg(row_bg),
                                    ),
                                    Span::styled(
                                        sha_part,
                                        Style::default().fg(theme.command_accent).bg(row_bg),
                                    ),
                                ];
                                if max_w > used_prefix {
                                    let subj_budget = max_w - used_prefix;
                                    let trunc_subj =
                                        truncate_to_width(&commit.subject, subj_budget);
                                    let subj_w =
                                        unicode_width::UnicodeWidthStr::width(trunc_subj.as_str());
                                    let padded = format!(
                                        "{trunc_subj}{}",
                                        " ".repeat(subj_budget.saturating_sub(subj_w))
                                    );
                                    spans.push(Span::styled(padded, style));
                                }
                                lines.push(Line::from(truncate_spans_to_width(spans, max_w)));
                            }
                        }
                    }
                    GitSidebarBodyFrame::WorkingTree { rows } => {
                        for item in rows.iter().take(inner_rect.height as usize) {
                            match item {
                                GitStatusRowFrame::Header {
                                    title,
                                    count,
                                    is_selected,
                                } => {
                                    let is_selected = *is_selected;
                                    let row_bg = if is_selected {
                                        theme.bg_surface0
                                    } else {
                                        theme.bg_mantle
                                    };
                                    let bar = if is_selected { "▎ " } else { "  " };
                                    let bar_fg = if is_selected && sidebar_focused {
                                        theme.border_focus
                                    } else {
                                        theme.fg_muted
                                    };
                                    let text = format!("{title} ({count})");
                                    let disp = truncate_to_width(&text, max_w.saturating_sub(2));
                                    let disp_w =
                                        unicode_width::UnicodeWidthStr::width(disp.as_str());
                                    let pad = " ".repeat(max_w.saturating_sub(2 + disp_w));
                                    let hdr_fg = if is_selected {
                                        theme.fg_primary
                                    } else {
                                        theme.fg_muted
                                    };
                                    let spans = truncate_spans_to_width(
                                        vec![
                                            Span::styled(
                                                bar.to_string(),
                                                Style::default().fg(bar_fg).bg(row_bg),
                                            ),
                                            Span::styled(
                                                format!("{disp}{pad}"),
                                                Style::default()
                                                    .fg(hdr_fg)
                                                    .bg(row_bg)
                                                    .add_modifier(Modifier::BOLD),
                                            ),
                                        ],
                                        max_w,
                                    );
                                    lines.push(Line::from(spans));
                                }
                                GitStatusRowFrame::File {
                                    name,
                                    status_char,
                                    open_comments,
                                    is_selected,
                                } => {
                                    let is_selected = *is_selected;
                                    let row_bg = if is_selected {
                                        theme.bg_surface0
                                    } else {
                                        theme.bg_mantle
                                    };
                                    let mut style =
                                        Style::default().bg(row_bg).fg(if is_selected {
                                            theme.fg_primary
                                        } else {
                                            theme.fg_secondary
                                        });
                                    if is_selected && sidebar_focused {
                                        style = style.add_modifier(Modifier::BOLD);
                                    }
                                    let bar = if is_selected { "▎ " } else { "  " };
                                    let bar_fg = if is_selected && sidebar_focused {
                                        theme.border_focus
                                    } else {
                                        theme.fg_muted
                                    };
                                    let st_char = status_char.to_string();
                                    let st_color = match status_char {
                                        'M' => theme.command_accent,
                                        'A' => theme.diff_add_fg,
                                        'D' => theme.diff_del_fg,
                                        '?' => theme.syntax_type,
                                        'R' => theme.normal_accent,
                                        _ => theme.fg_muted,
                                    };
                                    let icon = crate::icons::entry_icon(
                                        false, false, name, icon_style, theme,
                                    );
                                    let mut spans = vec![
                                        Span::styled(
                                            bar.to_string(),
                                            Style::default().fg(bar_fg).bg(row_bg),
                                        ),
                                        Span::styled(
                                            st_char,
                                            Style::default().fg(st_color).bg(row_bg),
                                        ),
                                        Span::styled(" ".to_string(), style),
                                        Span::styled(
                                            icon.glyph.to_string(),
                                            Style::default().fg(icon.color).bg(row_bg),
                                        ),
                                        Span::styled(" ".to_string(), style),
                                    ];
                                    let count = *open_comments;
                                    let count_badge = if count > 0 {
                                        if icon_style == "nerd" {
                                            format!(" 💬{count}")
                                        } else {
                                            format!(" [{count}]")
                                        }
                                    } else {
                                        String::new()
                                    };
                                    let count_width =
                                        unicode_width::UnicodeWidthStr::width(count_badge.as_str());
                                    let fixed_prefix_len = 2
                                        + 1
                                        + 1
                                        + unicode_width::UnicodeWidthStr::width(icon.glyph)
                                        + 1;
                                    if max_w > fixed_prefix_len {
                                        let avail = max_w - fixed_prefix_len;
                                        if !count_badge.is_empty() && avail > count_width + 1 {
                                            let max_name_width = avail - count_width;
                                            let display_name =
                                                truncate_to_width(name, max_name_width);
                                            let disp_w = unicode_width::UnicodeWidthStr::width(
                                                display_name.as_str(),
                                            );
                                            let padding =
                                                " ".repeat(max_name_width.saturating_sub(disp_w));
                                            spans.push(Span::styled(
                                                format!("{display_name}{padding}"),
                                                style,
                                            ));
                                            spans.push(Span::styled(
                                                count_badge,
                                                Style::default()
                                                    .fg(theme.command_accent)
                                                    .bg(row_bg),
                                            ));
                                        } else {
                                            let combined = format!("{name}{count_badge}");
                                            let display = truncate_to_width(&combined, avail);
                                            let disp_w = unicode_width::UnicodeWidthStr::width(
                                                display.as_str(),
                                            );
                                            let padding = " ".repeat(avail.saturating_sub(disp_w));
                                            spans.push(Span::styled(
                                                format!("{display}{padding}"),
                                                style,
                                            ));
                                        }
                                    }
                                    let mut row_spans = truncate_spans_to_width(spans, max_w);
                                    let used_w: usize = row_spans
                                        .iter()
                                        .map(|sp| {
                                            unicode_width::UnicodeWidthStr::width(
                                                sp.content.as_ref(),
                                            )
                                        })
                                        .sum();
                                    if used_w < max_w {
                                        row_spans
                                            .push(Span::styled(" ".repeat(max_w - used_w), style));
                                    }
                                    lines.push(Line::from(row_spans));
                                }
                            }
                        }
                    }
                }
                frame.render_widget(Paragraph::new(lines), inner_rect);
            }
            SidebarBodyFrame::Agents {
                focused,
                empty,
                rows,
            } => {
                render_agents_sidebar_body(
                    frame, inner_rect, *focused, *empty, rows, icon_style, theme,
                );
            }
            SidebarBodyFrame::Workspaces {
                focused,
                empty,
                rows,
            } => {
                render_workspaces_sidebar_body(
                    frame, inner_rect, *focused, *empty, rows, icon_style, theme,
                );
            }
            SidebarBodyFrame::Files { focused, rows } => {
                let sidebar_focused = *focused;
                let max_w = inner_rect.width as usize;
                let mut lines = Vec::new();

                for entry in rows.iter().take(inner_rect.height as usize) {
                    let is_selected = entry.is_selected;
                    let row_bg = if is_selected {
                        theme.bg_surface0
                    } else {
                        theme.bg_mantle
                    };
                    let mut style = Style::default().bg(row_bg).fg(if is_selected {
                        theme.fg_primary
                    } else {
                        theme.fg_secondary
                    });
                    if is_selected && sidebar_focused {
                        style = style.add_modifier(Modifier::BOLD);
                    }
                    let bar = if is_selected { "▎ " } else { "  " };
                    let bar_fg = if is_selected && sidebar_focused {
                        theme.border_focus
                    } else {
                        theme.fg_muted
                    };

                    let indent = " ".repeat(entry.depth * 2);
                    let icon = crate::icons::entry_icon(
                        entry.is_dir,
                        entry.expanded,
                        &entry.name,
                        icon_style,
                        theme,
                    );
                    let name_style = if entry.is_dir {
                        style.fg(theme.normal_accent)
                    } else {
                        style
                    };
                    let prefix_len =
                        2 + indent.len() + unicode_width::UnicodeWidthStr::width(icon.glyph);

                    let mut spans = vec![
                        Span::styled(bar.to_string(), Style::default().fg(bar_fg).bg(row_bg)),
                        Span::styled(indent, style),
                        Span::styled(
                            icon.glyph.to_string(),
                            Style::default().fg(icon.color).bg(row_bg),
                        ),
                    ];

                    if max_w > prefix_len {
                        let avail = max_w - prefix_len;
                        let clip_badge = entry.clipboard_cut.map(|cut| {
                            if cut {
                                (" [cut]", theme.diag_warn_fg)
                            } else {
                                (" [copy]", theme.command_accent)
                            }
                        });
                        if let Some((badge, badge_fg)) = clip_badge {
                            let badge_w = unicode_width::UnicodeWidthStr::width(badge);
                            if avail > badge_w + 1 {
                                let max_name_width = avail - badge_w;
                                let display_name = truncate_to_width(&entry.name, max_name_width);
                                let disp_w =
                                    unicode_width::UnicodeWidthStr::width(display_name.as_str());
                                let padding = " ".repeat(max_name_width.saturating_sub(disp_w));
                                spans.push(Span::styled(
                                    format!("{display_name}{padding}"),
                                    name_style,
                                ));
                                spans.push(Span::styled(
                                    badge.to_string(),
                                    Style::default().fg(badge_fg).bg(row_bg),
                                ));
                            } else {
                                let combined = format!("{}{badge}", entry.name);
                                let display = truncate_to_width(&combined, avail);
                                let disp_w =
                                    unicode_width::UnicodeWidthStr::width(display.as_str());
                                let padding = " ".repeat(avail.saturating_sub(disp_w));
                                spans.push(Span::styled(format!("{display}{padding}"), name_style));
                            }
                        } else {
                            let display_name = truncate_to_width(&entry.name, avail);
                            let disp_w =
                                unicode_width::UnicodeWidthStr::width(display_name.as_str());
                            let padding = " ".repeat(avail.saturating_sub(disp_w));
                            spans
                                .push(Span::styled(format!("{display_name}{padding}"), name_style));
                        }
                    }

                    lines.push(Line::from(truncate_spans_to_width(spans, max_w)));
                }
                frame.render_widget(Paragraph::new(lines), inner_rect);
            }
        }
    }

    if let Some(footer_rect) = sl.footer_row
        && footer_rect.width > 0
    {
        let footer_draw_rect = Rect::new(
            footer_rect.x,
            footer_rect.y,
            footer_rect.width.saturating_sub(right_pad),
            footer_rect.height,
        );
        let footer_hints: &[(&str, &str)] = match active_tab {
            vix_core::SidebarKind::Files | vix_core::SidebarKind::None => {
                &[("a", "new"), ("r", "rename"), ("d", "del"), ("v", "split")]
            }
            vix_core::SidebarKind::Git => match sb.git_view_mode {
                vix_core::GitViewMode::WorkingTree => {
                    &[("s", "stage"), ("c", "commit"), ("tab", "log")]
                }
                vix_core::GitViewMode::Commits => {
                    &[("↵", "diff"), ("tab", "changes"), ("q", "close")]
                }
            },
            vix_core::SidebarKind::Agents => &[("a", "agent"), ("n", "term"), ("f", "filter")],
            vix_core::SidebarKind::Workspaces => &[("a", "add"), ("w", "wt"), ("x", "rm")],
        };
        let hint_spans = build_two_tone_hint_spans(
            footer_hints,
            theme.bg_mantle,
            theme,
            footer_draw_rect.width as usize,
        );
        frame.render_widget(Paragraph::new(Line::from(hint_spans)), footer_draw_rect);
    }
}

fn render_status_bar(
    frame: &mut Frame<'_>,
    status_rect: Rect,
    status: &StatusBarFrame,
    theme: &Theme,
) {
    if status_rect.height == 0 || status_rect.width == 0 {
        return;
    }

    let mode_str = match status.mode {
        Mode::Normal => "  NORMAL  ",
        Mode::Command => "  COMMAND  ",
        Mode::Insert => "  INSERT  ",
        Mode::Visual => "  VISUAL  ",
        Mode::VisualLine => "  V-LINE  ",
        Mode::VisualBlock => "  V-BLOCK  ",
        Mode::Search => "  SEARCH  ",
        Mode::Picker => "  PICKER  ",
        Mode::GlobalSearch => "  SEARCH  ",
        Mode::Explorer => "  EXPLORER  ",
        Mode::GitSidebar => "  GIT  ",
        Mode::GitDiff => "  GIT DIFF  ",
        Mode::AgentsSidebar => "  AGENTS  ",
        Mode::WorkspacesSidebar => "  WORKSPACES  ",
        Mode::Terminal => "  TERMINAL  ",
        Mode::LspPicker => "  LSP PICKER  ",
    };

    let mantle_sec = Style::default().bg(theme.bg_mantle).fg(theme.fg_secondary);
    let mantle_muted = Style::default().bg(theme.bg_mantle).fg(theme.fg_muted);

    let mut left_spans = vec![
        Span::styled(mode_str.to_string(), theme.mode_label_style(status.mode)),
        Span::styled(status.file_label.clone(), mantle_sec),
        Span::styled(format!("{} ", status.buf_pos), mantle_muted),
    ];

    if let Some(ref label) = status.lsp_label {
        left_spans.push(Span::styled(
            format!("LSP:{label} "),
            Style::default().bg(theme.bg_mantle).fg(theme.fg_muted),
        ));
    }
    if status.diag_errors > 0 {
        left_spans.push(Span::styled(
            format!("E:{} ", status.diag_errors),
            Style::default().bg(theme.bg_mantle).fg(theme.diag_error_fg),
        ));
    }
    if status.diag_warnings > 0 {
        left_spans.push(Span::styled(
            format!("W:{} ", status.diag_warnings),
            Style::default().bg(theme.bg_mantle).fg(theme.diag_warn_fg),
        ));
    }

    let total_width = status_rect.width as usize;
    let right_width = unicode_width::UnicodeWidthStr::width(status.right_status.as_str());
    let max_left_width = total_width.saturating_sub(right_width);

    let truncated_left_spans = truncate_spans_to_width(left_spans, max_left_width);
    frame.render_widget(
        Paragraph::new(Line::from(truncated_left_spans)),
        Rect::new(
            status_rect.x,
            status_rect.y,
            max_left_width as u16,
            status_rect.height,
        ),
    );
    if total_width >= right_width && right_width > 0 {
        let rx = status_rect.right().saturating_sub(right_width as u16);
        frame.render_widget(
            Paragraph::new(Span::styled(status.right_status.clone(), mantle_muted)),
            Rect::new(rx, status_rect.y, right_width as u16, status_rect.height),
        );
    }
}

fn render_command_bar(frame: &mut Frame<'_>, cmd_rect: Rect, cmd: &CommandBarFrame, theme: &Theme) {
    if cmd_rect.height == 0 || cmd_rect.width == 0 {
        return;
    }

    let max_cmd_w = cmd_rect.width as usize;
    match cmd {
        CommandBarFrame::CommandInput { input, .. } => {
            let spans = truncate_spans_to_width(
                vec![
                    Span::styled(
                        ":".to_string(),
                        Style::default()
                            .bg(theme.bg_crust)
                            .fg(theme.command_accent)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        input.clone(),
                        Style::default().bg(theme.bg_crust).fg(theme.fg_primary),
                    ),
                ],
                max_cmd_w,
            );
            frame.render_widget(Paragraph::new(Line::from(spans)), cmd_rect);
        }
        CommandBarFrame::SearchInput { forward, input, .. } => {
            let prompt = if *forward { "/" } else { "?" };
            let spans = truncate_spans_to_width(
                vec![
                    Span::styled(
                        prompt.to_string(),
                        Style::default()
                            .bg(theme.bg_crust)
                            .fg(theme.command_accent)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        input.clone(),
                        Style::default().bg(theme.bg_crust).fg(theme.fg_primary),
                    ),
                ],
                max_cmd_w,
            );
            frame.render_widget(Paragraph::new(Line::from(spans)), cmd_rect);
        }
        CommandBarFrame::Message { kind, text } => {
            let style = match kind {
                MessageKind::Error => Style::default().bg(theme.bg_crust).fg(theme.error_fg),
                MessageKind::Info => Style::default().bg(theme.bg_crust).fg(theme.fg_secondary),
            };
            let disp = truncate_to_width(text, max_cmd_w);
            frame.render_widget(Paragraph::new(Span::styled(disp, style)), cmd_rect);
        }
        CommandBarFrame::IdleHints { hints } => {
            let refs: Vec<(&str, &str)> = hints
                .iter()
                .map(|(k, d)| (k.as_str(), d.as_str()))
                .collect();
            let spans = build_two_tone_hint_spans(&refs, theme.bg_crust, theme, max_cmd_w);
            frame.render_widget(Paragraph::new(Line::from(spans)), cmd_rect);
        }
        CommandBarFrame::Blank => {}
    }
}

fn render_global_attention_toast(
    frame: &mut Frame<'_>,
    workspace: Rect,
    gtoast: &vix_core::GlobalAttentionToast,
    theme: &Theme,
) {
    if workspace.width < 16 || workspace.height < 3 {
        return;
    }
    let toast_h = 2u16;
    let toast_y = workspace.y + 1;
    if toast_y.saturating_add(toast_h) > workspace.bottom() {
        return;
    }

    let accent_fg = match gtoast.toast.kind {
        vix_core::AttentionKind::Auth => theme.error_fg,
        _ => theme.command_accent,
    };
    let clean_ws = sanitize_single_line(&gtoast.workspace_name);
    let clean_title = format!("[{clean_ws}] {}", sanitize_single_line(&gtoast.toast.title));
    let clean_msg = sanitize_single_line(&gtoast.toast.message);
    let hint = "<leader>fw:switch";

    let right_inset = if workspace.width >= 20 { 2u16 } else { 0u16 };
    let max_w = workspace
        .width
        .saturating_sub(right_inset + 2)
        .min(64)
        .max(workspace.width.saturating_sub(right_inset).min(16));
    let title_w = unicode_width::UnicodeWidthStr::width(clean_title.as_str());
    let msg_w = unicode_width::UnicodeWidthStr::width(clean_msg.as_str());
    let hint_w = unicode_width::UnicodeWidthStr::width(hint);
    let desired_w = (2 + title_w + 2 + hint_w + 2).max(2 + msg_w + 2) as u16;
    let toast_w = desired_w.clamp(18.min(max_w), max_w);
    if toast_w < 8 {
        return;
    }

    let toast_x = workspace
        .right()
        .saturating_sub(toast_w + right_inset)
        .max(workspace.x);
    let toast_rect = Rect::new(toast_x, toast_y, toast_w, toast_h);

    frame.render_widget(ratatui::widgets::Clear, toast_rect);
    fill_rect(
        frame.buffer_mut(),
        toast_rect,
        Style::default().bg(theme.bg_surface0).fg(theme.fg_primary),
    );

    let bar_style = Style::default()
        .fg(accent_fg)
        .bg(theme.bg_surface0)
        .add_modifier(Modifier::BOLD);
    let show_hint = toast_w as usize >= hint_w + 10;
    let hint_reserve = if show_hint { hint_w + 3 } else { 2 };
    let title_budget = (toast_w as usize).saturating_sub(2 + hint_reserve);
    let disp_title = truncate_to_width(&clean_title, title_budget);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("▎ ".to_string(), bar_style),
            Span::styled(
                disp_title,
                Style::default()
                    .fg(theme.fg_primary)
                    .bg(theme.bg_surface0)
                    .add_modifier(Modifier::BOLD),
            ),
        ])),
        Rect::new(
            toast_rect.x,
            toast_rect.y,
            toast_w.saturating_sub(if show_hint { (hint_w + 1) as u16 } else { 0 }),
            1,
        ),
    );
    if show_hint {
        frame.render_widget(
            Paragraph::new(Span::styled(
                hint.to_string(),
                Style::default()
                    .fg(theme.fg_secondary)
                    .bg(theme.bg_surface0),
            )),
            Rect::new(
                toast_rect.right().saturating_sub((hint_w + 1) as u16),
                toast_rect.y,
                (hint_w + 1) as u16,
                1,
            ),
        );
    }

    let msg_budget = (toast_w as usize).saturating_sub(3);
    let disp_msg = truncate_to_width(&clean_msg, msg_budget);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("▎ ".to_string(), bar_style),
            Span::styled(
                disp_msg,
                Style::default()
                    .fg(theme.fg_secondary)
                    .bg(theme.bg_surface0),
            ),
        ])),
        Rect::new(toast_rect.x, toast_rect.y + 1, toast_w, 1),
    );
}

pub fn render_ui_frame(frame: &mut Frame<'_>, ui: &UiFrame, theme: &Theme) {
    let frame_area = frame.area();
    if frame_area.width == 0 || frame_area.height == 0 {
        return;
    }
    let area = from_layout_rect(ui.terminal_area).intersection(frame_area);
    let areas = WorkspaceAreas::from(ui.areas);

    if areas.workspace.width > 0 && areas.workspace.height > 0 {
        fill_rect(
            frame.buffer_mut(),
            areas.workspace,
            Style::default().bg(theme.bg_base).fg(theme.fg_primary),
        );
    }
    if areas.status.width > 0 && areas.status.height > 0 {
        fill_rect(
            frame.buffer_mut(),
            areas.status,
            Style::default().bg(theme.bg_mantle).fg(theme.fg_secondary),
        );
    }
    if areas.command.width > 0 && areas.command.height > 0 {
        fill_rect(
            frame.buffer_mut(),
            areas.command,
            Style::default().bg(theme.bg_crust).fg(theme.fg_secondary),
        );
    }

    if let (Some(tab_rect), Some(plan)) = (areas.tabline, &ui.tabline) {
        render_tabline(frame, tab_rect, plan, theme);
    }

    match &ui.body {
        WorkspaceBodyFrame::GitDiff(diff) => render_git_diff_body(frame, diff, ui.mode, theme),
        WorkspaceBodyFrame::Panes { panes, dividers } => {
            render_split_dividers(frame, dividers, theme);
            for pane in panes {
                if pane.rect.width == 0 || pane.rect.height == 0 {
                    continue;
                }
                match &pane.content {
                    PaneContentFrame::Terminal(term) => {
                        render_terminal_pane(frame, term, ui.mode, theme);
                    }
                    PaneContentFrame::Editor(ed) => {
                        render_editor_pane(frame, pane.is_active, ed, ui.mode, theme);
                    }
                }
            }
        }
    }

    if let Some(ref sb) = ui.sidebar {
        render_sidebar(frame, sb, ui.transparent_bg, &ui.icon_style, theme);
    }

    if let Some(ref status) = ui.status_bar {
        render_status_bar(frame, areas.status, status, theme);
    }

    if let Some(ref cmd) = ui.command_bar {
        render_command_bar(frame, areas.command, cmd, theme);
    }

    if let Some(ref hp) = ui.hover_popup {
        render_hover_popup(frame, hp, theme);
    }

    // Render floating attention toast BEFORE modal popups so active popups always dim & paint on top.
    if let Some(ref toast) = ui.attention_toast {
        render_attention_toast(frame, areas.workspace, toast, theme);
    }

    if let Some(ref gp) = ui.git_prompt {
        render_git_prompt(frame, area, gp, theme);
    }
    if let Some(ref ep) = ui.explorer_prompt {
        render_explorer_prompt(frame, area, ep, theme);
    }
    if let Some(ref ap) = ui.agents_prompt {
        render_agents_prompt(frame, area, ap, theme);
    }
    if let Some(ref wp) = ui.workspaces_prompt {
        render_workspaces_prompt(frame, area, wp, theme);
    }
    if let Some(ref tcp) = ui.term_comment_popup {
        render_term_comment_popup(frame, area, tcp, theme);
    }
    if let Some(ref pm) = ui.picker_modal {
        render_picker_modal(frame, area, pm, theme);
    }
    if let Some(ref gsm) = ui.global_search_modal {
        render_global_search(frame, area, gsm, theme);
    }
    if let Some(ref lpm) = ui.lsp_picker_modal {
        render_lsp_picker(frame, area, lpm, theme);
    }
    if let Some(ref gtoast) = ui.global_toast {
        render_global_attention_toast(frame, areas.workspace, gtoast, theme);
    }

    if let Some(cur) = ui.cursor
        && cur.x < frame_area.right()
        && cur.y < frame_area.bottom()
    {
        frame.set_cursor_position((cur.x, cur.y));
    }
}

pub fn render(frame: &mut Frame<'_>, state: &AppState, theme: &Theme) {
    let ui = state.build_ui_frame(to_layout_rect(frame.area()));
    render_ui_frame(frame, &ui, theme);
}

pub fn render_hub(frame: &mut Frame<'_>, hub: &vix_core::WorkspaceHub, theme: &Theme) {
    let ui = hub.build_ui_frame(to_layout_rect(frame.area()));
    render_ui_frame(frame, &ui, theme);
}
#[cfg(test)]
#[allow(unused_variables)]
mod tests {

    #[test]
    fn hover_popup_never_overwrites_neighboring_panes() {
        let hover =
            vix_core::lsp::ui_state::HoverPopupState::from_markdown("very long explanation", 0, 0);
        let theme = Theme::default();
        let mut frame = ratatui::Terminal::new(ratatui::backend::TestBackend::new(20, 10)).unwrap();

        let _ = frame
            .draw(|f| {
                // pane is 8 cols wide, from x=2 to x=10
                let pane_rect = Rect::new(2, 2, 8, 8);
                if let Some(hp) = vix_core::build_hover_popup_frame_for_rect(
                    to_layout_rect(pane_rect),
                    5,
                    5,
                    &hover,
                ) {
                    render_hover_popup(f, &hp, &theme);
                }
            })
            .unwrap();

        let backend = frame.backend();
        let buf = backend.buffer();

        // Assert nothing is drawn before x=2 or after x=9
        for y in 0..10 {
            for x in 0..20 {
                let cell = buf.cell((x, y));
                if !(2..10).contains(&x) {
                    assert_eq!(cell.unwrap().symbol(), " ");
                }
            }
        }
    }

    #[test]
    fn test_explorer_rendering_docked_sidebar() {
        let buf = VixBuffer::from_text("fn main() {}", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        state.mode = Mode::Explorer;
        state.explorer.visible = true;
        state.explorer.entries = vec![
            vix_core::ExplorerEntry {
                path: std::path::PathBuf::from("src"),
                name: "src".to_string(),
                is_dir: true,
                depth: 0,
                expanded: true,
            },
            vix_core::ExplorerEntry {
                path: std::path::PathBuf::from("src/main.rs"),
                name: "main.rs".to_string(),
                is_dir: false,
                depth: 1,
                expanded: false,
            },
            vix_core::ExplorerEntry {
                path: std::path::PathBuf::from("src/test.yaml"),
                name: "test.yaml".to_string(),
                is_dir: false,
                depth: 1,
                expanded: false,
            },
            vix_core::ExplorerEntry {
                path: std::path::PathBuf::from("src/test.go"),
                name: "test.go".to_string(),
                is_dir: false,
                depth: 1,
                expanded: false,
            },
        ];

        // test nerd mode
        state.icon_style = "nerd".to_string();
        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 80, 24));
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 80, 24);

        let mut found_files_title = false;
        let mut found_expanded_dir = false;
        let mut found_rs = false;
        let mut found_yaml = false;
        let mut found_go = false;
        for y in 0..24 {
            let row = (0..80)
                .map(|x| buffer.cell((x, y)).unwrap().symbol())
                .collect::<String>();
            if row.contains(" files ") {
                found_files_title = true;
            }
            if row.contains("▾ \u{f07c} src") {
                found_expanded_dir = true;
            }
            if row.contains("    \u{e7a8} main.rs") {
                found_rs = true;
            }
            if row.contains("    \u{e6a8} test.yaml") {
                found_yaml = true;
            }
            if row.contains("    \u{e627} test.go") {
                found_go = true;
            }
        }
        assert!(found_files_title);
        assert!(found_expanded_dir);
        assert!(found_rs);
        assert!(found_yaml);
        assert!(found_go);

        // test ascii mode
        state.icon_style = "ascii".to_string();
        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 80, 24));
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 80, 24);

        let mut found_expanded_dir_ascii = false;
        let mut found_rs_ascii = false;
        for y in 0..24 {
            let row = (0..80)
                .map(|x| buffer.cell((x, y)).unwrap().symbol())
                .collect::<String>();
            if row.contains("▾ src") {
                found_expanded_dir_ascii = true;
            }
            if row.contains("    • main.rs") {
                found_rs_ascii = true;
            }
        }
        assert!(found_expanded_dir_ascii);
        assert!(found_rs_ascii);
    }

    #[test]
    fn test_explorer_popups_rendering() {
        let buf = VixBuffer::from_text("", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        state.mode = Mode::Explorer;
        state.explorer.visible = true;

        // CREATE popup
        let mut prompt = vix_core::PromptState::new();
        prompt.set_input_end("test.rs");
        state.explorer.prompt = Some(vix_core::ExplorerPrompt {
            kind: vix_core::ExplorerPromptKind::Create {
                parent_dir: std::path::PathBuf::from("."),
            },
            prompt,
        });

        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 80, 24));
        let (buffer, cursor) = render_to_buffer_and_cursor(&mut state, 80, 24);

        let mut found_create_title = false;
        let mut found_input = false;
        for y in 0..24 {
            let row = (0..80)
                .map(|x| buffer.cell((x, y)).unwrap().symbol())
                .collect::<String>();
            if row.contains(" New File / Dir ") {
                found_create_title = true;
            }
            if row.contains("test.rs") {
                found_input = true;
            }
        }
        assert!(found_create_title);
        assert!(found_input);

        let (cx, cy) = cursor.unwrap();
        // popup_height = 6 -> popup_y = 9, pad_y = 1 -> header at y=10, input row at y=11;
        // popup_width = 50 -> popup_x = 15, pad_x = 2 -> input_x = 17, prefix "  > " (4) + "test.rs" (7) = 28
        assert_eq!(cy, 11);
        assert_eq!(cx, 17 + 4 + 7);
    }

    #[test]
    fn test_explorer_tiny_terminal() {
        let buf = VixBuffer::from_text("", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        state.mode = Mode::Explorer;
        state.explorer.visible = true;

        // Small enough that popups won't render but won't panic
        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 16, 8));
        let _ = render_to_buffer_and_cursor(&mut state, 16, 8);

        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 8, 4));
        let _ = render_to_buffer_and_cursor(&mut state, 8, 4);

        // No panics means success
    }

    use super::*;
    use crate::layout::compute_layout;
    use ratatui::buffer::Buffer;
    use ratatui::{Terminal, backend::TestBackend};
    use std::path::PathBuf;
    use vix_core::{AppState, Buffer as VixBuffer, Command, Config, Direction, InsertPosition};

    #[test]
    fn test_multipane_rendering_regression() {
        let short_buf = VixBuffer::from_text("line 1\nline 2\nline 3", None);
        let mut long_text = String::new();
        for i in 1..=30 {
            long_text.push_str(&format!("long line {}\n", i));
        }
        let long_buf = VixBuffer::from_text(&long_text, None);

        let config = Config::default();
        let mut state = AppState::from_buffers(vec![short_buf, long_buf], &config);

        // Split and switch to long_buf in one of the panes
        let _ = state.dispatch(Command::SplitPane {
            axis: vix_core::SplitAxis::Horizontal,
            path: None,
        });
        let _ = state.dispatch(Command::NextBuffer);

        // Focus the first pane (short buf) to make the long buf inactive
        let _ = state.dispatch(Command::FocusPane(Direction::Up));

        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 80, 80));
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 80, 80);

        let mut found_long_line_30 = false;
        for y in 0..80 {
            let row = (0..80)
                .map(|x| buffer.cell((x, y)).unwrap().symbol())
                .collect::<String>();
            if row.contains("long line 30") {
                found_long_line_30 = true;
            }
        }
        assert!(
            found_long_line_30,
            "Inactive pane should render all visible lines"
        );
    }

    fn get_line(buf: &Buffer, y: u16) -> String {
        let mut s = String::new();
        for x in 0..buf.area.width {
            s.push_str(buf.cell((x, y)).unwrap().symbol());
        }
        s
    }

    fn render_to_buffer_and_cursor(
        state: &mut AppState,
        width: u16,
        height: u16,
    ) -> (Buffer, Option<(u16, u16)>) {
        crate::terminal::sync_viewport(state, ratatui::layout::Rect::new(0, 0, width, height));
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        let theme = crate::resolve_theme(state);
        terminal.draw(|f| render(f, state, &theme)).unwrap();
        let pos = terminal.get_cursor_position().map(|p| (p.x, p.y)).ok();
        (terminal.backend().buffer().clone(), pos)
    }

    #[test]
    fn renders_normal_mode_border_gutter_eof_tildes_status_pill_and_cursor() {
        let buf = VixBuffer::from_text("fn main() {}\n", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = false;
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });

        let (buffer, cursor) = render_to_buffer_and_cursor(&mut state, 40, 8);

        let l0 = get_line(&buffer, 0);
        assert!(l0.contains("test.rs") && !l0.contains('╭'));

        let l1 = get_line(&buffer, 1);
        assert!(l1.contains(" 1  fn main() {}"), "Actual line 1: {:?}", l1);

        let l2 = get_line(&buffer, 2);
        assert!(l2.contains("~"));

        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains(" NORMAL "));
        assert!(status_line.contains("test.rs"));
        assert!(status_line.contains("1:4"));

        let layout = compute_layout(Rect::new(0, 0, 40, 8), state.buffer.line_count());
        assert_eq!(cursor, Some((layout.text.x + 3, layout.text.y)));
    }

    #[test]
    fn renders_command_mode_pill_input_and_command_cursor() {
        let buf = VixBuffer::from_text("", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = false;
        state.dispatch(Command::EnterCommandMode);
        state.dispatch(Command::CommandPushChar('q'));

        let (buffer, cursor) = render_to_buffer_and_cursor(&mut state, 40, 8);

        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains(" COMMAND "));

        let command_line = get_line(&buffer, 7);
        assert!(command_line.starts_with(":q"));

        let layout = compute_layout(Rect::new(0, 0, 40, 8), state.buffer.line_count());
        assert_eq!(cursor, Some((2, layout.command.y)));
    }

    #[test]
    fn renders_wide_chars_clipped_at_left_and_right_viewport_edges_without_panic() {
        let buf = VixBuffer::from_text("a界b界c界", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = false;
        state.wrap = false;
        state.viewport.left_col = 2;

        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 20, 8);
        assert_eq!(buffer.area.width, 20);
        assert_eq!(buffer.area.height, 8);
    }

    #[test]
    fn renders_tiny_terminal_without_panic() {
        let buf = VixBuffer::from_text("text", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        // state.wrap = false; (immutable)

        let (buf4x2, _) = render_to_buffer_and_cursor(&mut state, 4, 2);
        assert_eq!(buf4x2.area.width, 4);

        let (buf1x1, _) = render_to_buffer_and_cursor(&mut state, 1, 1);
        assert_eq!(buf1x1.area.width, 1);
    }

    #[test]
    fn renders_insert_mode_red_border_pill_dirty_badge_and_eol_cursor() {
        let buf = VixBuffer::from_text("hi", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = false;

        state.dispatch(Command::EnterInsertMode(InsertPosition::LineEnd));
        state.dispatch(Command::InsertChar('!'));

        let theme = Theme::default();
        let (buffer, cursor) = render_to_buffer_and_cursor(&mut state, 40, 8);

        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains(" INSERT "));
        assert!(status_line.contains("[+]"));
        assert!(!status_line.contains("[RO]"));

        assert_eq!(buffer.cell((2, 6)).unwrap().fg, theme.insert_accent);
        assert_eq!(buffer.cell((2, 6)).unwrap().bg, theme.bg_mantle);

        let layout = compute_layout(
            ratatui::layout::Rect::new(0, 0, 40, 8),
            state.buffer.line_count(),
        );
        assert_eq!(cursor, Some((layout.text.x + 3, layout.text.y)));
    }

    #[test]
    fn renders_normal_cursor_aligned_when_scrolled_past_tabs_and_wide_chars() {
        let buf = VixBuffer::from_text("\t界abcd", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = false;
        state.wrap = false;

        // Move to 'c'
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });

        state.viewport.left_col = 3;

        let (buffer, cursor) = render_to_buffer_and_cursor(&mut state, 40, 8);
        let layout = compute_layout(
            ratatui::layout::Rect::new(0, 0, 40, 8),
            state.buffer.line_count(),
        );

        assert_eq!(cursor, Some((layout.text.x + 5, layout.text.y)));
    }

    #[test]
    fn renders_pending_key_indicator_and_clamps_long_unicode_command_cursor() {
        let buf = VixBuffer::from_text("abc", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = false;

        // Send 'g' directly to handle_key to get a pending key
        use vix_core::{KeyCode, KeyEvent};
        state.handle_key(KeyEvent::plain(KeyCode::Char('g')));

        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 40, 8);
        let status_line = get_line(&buffer, 6);
        // It should contain 'g' right before the line/col indicator
        assert!(status_line.contains("g"));

        state.dispatch(Command::EnterCommandMode);
        for _ in 0..50 {
            state.dispatch(Command::CommandPushChar('界'));
        }

        let (_buffer2, cursor2) = render_to_buffer_and_cursor(&mut state, 20, 8);
        let layout = compute_layout(
            ratatui::layout::Rect::new(0, 0, 20, 8),
            state.buffer.line_count(),
        );

        assert!(cursor2.unwrap().0 < layout.command.x + layout.command.width);
    }
    #[test]
    fn renders_visual_and_visual_line_blue_border_pill_and_selection_highlight() {
        use vix_core::command::{Direction, VisualKind};
        let buf = VixBuffer::from_text("a界👍b\n\nc", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = false;

        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 2,
        });
        state.dispatch(Command::EnterVisual(VisualKind::Char));
        state.dispatch(Command::Move {
            dir: Direction::Left,
            count: 1,
        });

        let theme = Theme::default();
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 40, 8);

        assert_eq!(buffer.cell((2, 6)).unwrap().fg, theme.visual_accent);
        assert_eq!(buffer.cell((2, 6)).unwrap().bg, theme.bg_mantle);

        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains(" VISUAL "));

        let layout = compute_layout(
            ratatui::layout::Rect::new(0, 0, 40, 8),
            state.buffer.line_count(),
        );
        assert_ne!(
            buffer.cell((layout.text.x, layout.text.y)).unwrap().bg,
            theme.selection_bg
        );
        assert_eq!(
            buffer.cell((layout.text.x + 1, layout.text.y)).unwrap().bg,
            theme.selection_bg
        );
        assert_eq!(
            buffer.cell((layout.text.x + 3, layout.text.y)).unwrap().bg,
            theme.selection_bg
        );

        state.dispatch(Command::EnterVisual(VisualKind::Line));
        state.dispatch(Command::Move {
            dir: Direction::Down,
            count: 1,
        });

        let (buffer2, _) = render_to_buffer_and_cursor(&mut state, 40, 8);
        let status_line2 = get_line(&buffer2, 6);
        assert!(status_line2.contains(" V-LINE "));
        assert_eq!(
            buffer2.cell((layout.text.x, layout.text.y + 1)).unwrap().bg,
            theme.selection_bg
        );
    }

    #[test]
    fn renders_search_prompt_pill_match_highlights_and_cursor() {
        use vix_core::search::SearchDirection;
        let buf = VixBuffer::from_text("foo bar foo", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = false;

        state.dispatch(Command::EnterSearch(SearchDirection::Forward));
        state.dispatch(Command::SearchPushChar('f'));
        state.dispatch(Command::SearchPushChar('o'));
        state.search.highlighted = true;
        state.dispatch(Command::SearchPushChar('o'));
        state.search.highlighted = true;

        let theme = Theme::default();
        let (buffer, cursor) = render_to_buffer_and_cursor(&mut state, 40, 8);

        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains(" SEARCH "));
        let command_line = get_line(&buffer, 7);
        assert!(
            command_line.starts_with("/foo"),
            "command_line was: {:?}",
            command_line
        );

        let layout = compute_layout(
            ratatui::layout::Rect::new(0, 0, 40, 8),
            state.buffer.line_count(),
        );
        assert_eq!(cursor, Some((layout.command.x + 4, layout.command.y)));

        assert_eq!(
            buffer.cell((layout.text.x, layout.text.y)).unwrap().bg,
            theme.search_current_bg
        );
        assert_eq!(
            buffer.cell((layout.text.x + 1, layout.text.y)).unwrap().bg,
            theme.search_current_bg
        );
        assert_eq!(
            buffer.cell((layout.text.x + 8, layout.text.y)).unwrap().bg,
            theme.search_match_bg
        );
        assert_eq!(
            buffer.cell((layout.text.x + 9, layout.text.y)).unwrap().bg,
            theme.search_match_bg
        );
        assert_eq!(
            buffer.cell((layout.text.x + 10, layout.text.y)).unwrap().bg,
            theme.search_match_bg
        );
    }

    #[test]
    fn renders_pending_count_and_operator_in_status_bar() {
        use vix_core::{KeyCode, KeyEvent};
        let buf = VixBuffer::from_text("test", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = false;

        state.handle_key(KeyEvent::plain(KeyCode::Char('3')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('d')));

        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 40, 8);
        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains("3d"));
    }

    #[test]
    fn renders_pending_clipboard_register_sequence_in_status_bar() {
        use vix_core::{KeyCode, KeyEvent};
        let buf = VixBuffer::from_text("test", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = false;

        state.handle_key(KeyEvent::plain(KeyCode::Char('"')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('+')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('y')));

        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 40, 8);
        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains("\"+y"));
    }

    #[test]
    fn renders_visual_block_blue_border_pill_and_rectangular_highlight() {
        let buf = VixBuffer::from_text("abcde\n12345\nVWXYZ", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = false;

        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });
        state.dispatch(Command::EnterVisual(vix_core::command::VisualKind::Block));
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 2,
        });
        state.dispatch(Command::Move {
            dir: Direction::Down,
            count: 1,
        });

        let theme = Theme::default();
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 40, 8);

        // Check typographic mode label accent on mantle
        assert_eq!(buffer.cell((2, 6)).unwrap().fg, theme.visual_accent);
        assert_eq!(buffer.cell((2, 6)).unwrap().bg, theme.bg_mantle);
        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains(" V-BLOCK "));

        let layout = compute_layout(
            ratatui::layout::Rect::new(0, 0, 40, 8),
            state.buffer.line_count(),
        );

        // highlight should be on col 1 to 3 for line 0 and 1.
        for line in 0..2 {
            assert_ne!(
                buffer
                    .cell((layout.text.x, layout.text.y + line))
                    .unwrap()
                    .bg,
                theme.selection_bg
            );
            assert_eq!(
                buffer
                    .cell((layout.text.x + 1, layout.text.y + line))
                    .unwrap()
                    .bg,
                theme.selection_bg
            );
            assert_eq!(
                buffer
                    .cell((layout.text.x + 3, layout.text.y + line))
                    .unwrap()
                    .bg,
                theme.selection_bg
            );
            assert_ne!(
                buffer
                    .cell((layout.text.x + 4, layout.text.y + line))
                    .unwrap()
                    .bg,
                theme.selection_bg
            );
        }
        // Line 2 should have no highlight
        assert_ne!(
            buffer
                .cell((layout.text.x + 1, layout.text.y + 2))
                .unwrap()
                .bg,
            theme.selection_bg
        );
    }

    #[test]
    fn renders_hybrid_relative_line_numbers_and_highlights_current_line() {
        let buf = VixBuffer::from_text("L1\nL2\nL3\nL4\nL5", Some(PathBuf::from("test.rs")));
        let config = Config {
            relative_number: true,
            ..Config::default()
        };
        let mut state = AppState::new(buf, &config);
        state.wrap = false;
        state.dispatch(Command::Move {
            dir: Direction::Down,
            count: 2,
        }); // line 3 (index 2)

        let theme = Theme::default();
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 40, 10);

        let l1 = get_line(&buffer, 1);
        let l2 = get_line(&buffer, 2);
        let l3 = get_line(&buffer, 3);
        let l4 = get_line(&buffer, 4);
        let l5 = get_line(&buffer, 5);

        assert!(l1.starts_with("  2  L1"), "got l1={l1:?}");
        assert!(l2.starts_with("  1  L2"), "got l2={l2:?}");
        assert!(l3.starts_with("  3  L3"), "got l3={l3:?}");
        assert!(l4.starts_with("  1  L4"), "got l4={l4:?}");
        assert!(l5.starts_with("  2  L5"), "got l5={l5:?}");
        assert_eq!(buffer.cell((2, 3)).unwrap().fg, theme.fg_primary);
        assert!(
            buffer
                .cell((2, 3))
                .unwrap()
                .modifier
                .contains(Modifier::BOLD)
        );
    }

    #[test]
    fn renders_mid_line_prompt_cursor_for_command_and_search_with_unicode() {
        let buf = VixBuffer::from_text("abc", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = false;

        state.dispatch(Command::EnterCommandMode);
        for c in "e 界b".chars() {
            state.dispatch(Command::CommandPushChar(c));
        }
        state.dispatch(Command::PromptMoveLeft);

        let (buffer, cursor) = render_to_buffer_and_cursor(&mut state, 40, 8);
        let layout = compute_layout(
            ratatui::layout::Rect::new(0, 0, 40, 8),
            state.buffer.line_count(),
        );
        // "e 界" -> 1 + 2 + 2 = 5 -> x + 5
        assert_eq!(cursor, Some((layout.command.x + 5, layout.command.y)));

        state.dispatch(Command::SubmitCommandLine);
        state.dispatch(Command::EnterSearch(
            vix_core::search::SearchDirection::Forward,
        ));
        for c in "a界b".chars() {
            state.dispatch(Command::SearchPushChar(c));
        }
        state.dispatch(Command::PromptMoveLeft);
        let (_, cursor) = render_to_buffer_and_cursor(&mut state, 40, 8);
        // "a界" -> 1 + 2 = 3 -> x + 1 (prompt '/') + 3 = x + 4
        assert_eq!(cursor, Some((layout.command.x + 4, layout.command.y)));
    }

    #[test]
    fn renders_vi_express_welcome_screen_on_empty_unnamed_startup_and_hides_on_edit_or_tiny_terminal()
     {
        let buf = VixBuffer::empty();
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = false;

        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 60, 16);
        let screen = (0..16)
            .map(|i| get_line(&buffer, i as u16))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(screen.contains("vi express"));
        assert!(screen.contains(":e <file>"));
        assert!(screen.contains(":help"));

        let (small_buffer, _) = render_to_buffer_and_cursor(&mut state, 10, 5);
        let small_screen = (0..5)
            .map(|i| get_line(&small_buffer, i as u16))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!small_screen.contains("vi express"));

        let (narrow_buf1, _) = render_to_buffer_and_cursor(&mut state, 38, 12);
        let narrow_screen1 = (0..12)
            .map(|i| get_line(&narrow_buf1, i as u16))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(narrow_screen1.contains("vi express"));
        for y in 1..9 {
            assert_ne!(narrow_buf1.cell((37, y)).unwrap().symbol(), "│");
        }

        let (narrow_buf2, _) = render_to_buffer_and_cursor(&mut state, 34, 10);
        for y in 1..7 {
            assert_ne!(narrow_buf2.cell((33, y)).unwrap().symbol(), "│");
        }

        state.dispatch(Command::EnterInsertMode(
            vix_core::command::InsertPosition::BeforeCursor,
        ));
        let (buffer_ins, _) = render_to_buffer_and_cursor(&mut state, 60, 16);
        let screen_ins = (0..16)
            .map(|i| get_line(&buffer_ins, i as u16))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!screen_ins.contains("vi express"));

        state.dispatch(Command::ExitInsertMode);
        let (buffer_norm, _) = render_to_buffer_and_cursor(&mut state, 60, 16);
        let screen_norm = (0..16)
            .map(|i| get_line(&buffer_norm, i as u16))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!screen_norm.contains("vi express"));

        let buf2 = VixBuffer::from_text("", Some(PathBuf::from("empty.rs")));
        let mut state2 = AppState::new(buf2, &config);
        let (buffer_file, _) = render_to_buffer_and_cursor(&mut state2, 60, 16);
        let screen_file = (0..16)
            .map(|i| get_line(&buffer_file, i as u16))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!screen_file.contains("vi express"));
    }

    #[test]
    fn renders_multi_pane_active_inactive_borders_titles_and_live_sync() {
        use vix_core::layout_tree::SplitAxis;
        let buf1 = VixBuffer::from_text("file1", Some(PathBuf::from("file1.rs")));
        let buf2 = VixBuffer::from_text("file2", Some(PathBuf::from("file2.rs")));
        let config = Config::default();
        let mut state = AppState::from_buffers(vec![buf1, buf2], &config);

        state.dispatch(Command::SplitPane {
            axis: SplitAxis::Vertical,
            path: None,
        });

        // Sync viewport
        crate::sync_viewport(&mut state, Rect::new(0, 0, 80, 20));

        let theme = Theme::default();
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 80, 20);

        // Row 1 renders quiet 1-row split headers; x=40 is 1-cell vertical hairline `▏`
        assert_eq!(buffer.cell((0, 1)).unwrap().bg, theme.bg_mantle);
        assert_eq!(buffer.cell((40, 1)).unwrap().symbol(), "▏");
        assert_eq!(buffer.cell((41, 1)).unwrap().fg, theme.normal_accent);
        assert_eq!(buffer.cell((41, 1)).unwrap().bg, theme.bg_surface0);

        let hdr_row = get_line(&buffer, 1);
        let hdr_chars: Vec<char> = hdr_row.chars().collect();
        let left_slice: String = hdr_chars[0..40].iter().collect();
        let right_slice: String = hdr_chars[41..80].iter().collect();
        assert!(
            left_slice.contains("file1.rs"),
            "Expected title for file1.rs in left pane, got {left_slice:?}"
        );
        assert!(
            right_slice.contains("file1.rs"),
            "Expected title for file1.rs in right pane, got {right_slice:?}"
        );

        // Both panes show the LIVE text because they share the same buffer.
        state.dispatch(Command::EnterInsertMode(
            vix_core::InsertPosition::BeforeCursor,
        ));
        for c in "LIVE ".chars() {
            state.dispatch(Command::InsertChar(c));
        }

        let (buffer2, _) = render_to_buffer_and_cursor(&mut state, 80, 20);
        assert_eq!(buffer2.cell((41, 1)).unwrap().fg, theme.insert_accent);

        let l2 = get_line(&buffer2, 2);
        let l2_chars: Vec<char> = l2.chars().collect();
        let left_slice: String = l2_chars[0..40].iter().collect();
        let right_slice: String = l2_chars[41..80].iter().collect();
        assert!(left_slice.contains("LIVE "), "Expected LIVE in left slice");
        assert!(
            right_slice.contains("LIVE "),
            "Expected LIVE in right slice"
        );
    }

    #[test]
    fn renders_multi_buffer_status_indicator_only_when_multiple_buffers() {
        let buf1 = VixBuffer::from_text("file1", Some(PathBuf::from("file1.rs")));
        let buf2 = VixBuffer::from_text("file2", Some(PathBuf::from("file2.rs")));
        let config = Config::default();
        let mut state = AppState::from_buffers(vec![buf1, buf2], &config);

        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 80, 24);
        let status = get_line(&buffer, 22);
        assert!(status.contains("[buf 1/2]"));
    }

    #[test]
    fn renders_fuzzy_picker_modal_with_query_highlights_and_handles_tiny_terminal() {
        use vix_core::picker::PickerKind;
        let buf1 = VixBuffer::from_text("fn main() {}", Some(PathBuf::from("main.rs")));
        let config = Config::default();
        let mut state = AppState::from_buffers(vec![buf1], &config);

        state.dispatch(Command::OpenPicker(PickerKind::Buffers));
        for c in "main".chars() {
            state.dispatch(Command::PickerPushChar(c));
        }

        let theme = Theme::default();
        let (buffer, cursor) = render_to_buffer_and_cursor(&mut state, 80, 24);

        let mut found_title = false;
        let mut found_prompt = false;
        let mut found_item = false;

        for i in 0..24 {
            let l = get_line(&buffer, i);
            if l.contains("Buffers [All · Tab:filter] (1/1)") {
                found_title = true;
            }
            if l.contains("> main") {
                found_prompt = true;
            }
            if l.contains("main.rs") && i == 8 {
                found_item = true;
                let mut found_selection_bg = false;
                for col in 10..70 {
                    if buffer.cell((col, i)).unwrap().bg == theme.selection_bg {
                        found_selection_bg = true;
                    }
                }
                assert!(found_selection_bg, "Expected selection bg in item line");

                let mut found_match_highlight = false;
                for col in 10..70 {
                    let cell = buffer.cell((col, i)).unwrap();
                    if cell.fg == theme.command_accent && cell.modifier.contains(Modifier::BOLD) {
                        found_match_highlight = true;
                        break;
                    }
                }
                assert!(
                    found_match_highlight,
                    "Expected highlighted match character"
                );
            }
        }
        assert!(found_title, "Expected Buffers modal title");
        assert!(found_prompt, "Expected prompt line");
        assert!(found_item, "Expected item line");

        // modal_w=60 (x=10), modal_h=16 (y=4), pad_x=2, pad_y=1 -> inner=(12, 5), input at y=6, "  > main" -> 12+4+4 = 20
        assert_eq!(cursor, Some((20, 6)));

        // Push wide char
        state.dispatch(Command::PickerPushChar('界'));
        let (_, cursor2) = render_to_buffer_and_cursor(&mut state, 80, 24);
        assert_eq!(cursor2.unwrap().0, cursor.unwrap().0 + 2); // 17 + 2 = 19

        let (tiny_buf, _) = render_to_buffer_and_cursor(&mut state, 10, 4);
        assert_eq!(tiny_buf.area.width, 10);
    }

    #[test]
    fn renders_fuzzy_picker_multibyte_unicode_char_highlights() {
        use vix_core::picker::{PickerItem, PickerKind};
        let buf1 = VixBuffer::from_text("", Some(PathBuf::from("dummy.rs")));
        let config = Config::default();
        let mut state = AppState::from_buffers(vec![buf1], &config);

        let items = vec![PickerItem {
            label: "界_main.rs".to_string(),
            path: None,
            doc_id: None,
            badge: "".to_string(),
            kind_tag: None,
            workspace_id: None,
            detail: None,
        }];
        state.picker = Some(vix_core::picker::PickerState::new(PickerKind::Files, items));
        state.mode = Mode::Picker;
        for c in "main".chars() {
            state.dispatch(Command::PickerPushChar(c));
        }

        let theme = Theme::default();
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 80, 24);

        let mut found_item_line = None;
        for i in 0..24 {
            let l = get_line(&buffer, i);
            if l.contains("main.rs") {
                found_item_line = Some(i);
                break;
            }
        }

        let item_line = found_item_line.expect("Expected to find item line");

        let mut m_count = 0;
        for col in 0..80 {
            let cell = buffer.cell((col, item_line)).unwrap();
            if cell.fg == theme.command_accent && cell.modifier.contains(Modifier::BOLD) {
                let symbol = cell.symbol();
                assert!(
                    symbol == "m" || symbol == "a" || symbol == "i" || symbol == "n",
                    "Unexpected highlighted character: {}",
                    symbol
                );
                m_count += 1;
            } else if cell.symbol() == "界" || cell.symbol() == "_" {
                assert_ne!(
                    cell.fg, theme.command_accent,
                    "Expected '界' or '_' to NOT be highlighted"
                );
            }
        }
        assert_eq!(m_count, 4, "Expected 'm', 'a', 'i', 'n' to be highlighted");
    }

    #[test]
    fn test_segment_style_unconditionally() {
        let theme = Theme::default();
        use vix_core::SyntaxKind;
        let s = theme.segment_style(
            Some(SyntaxKind::Keyword),
            Some(vix_core::HighlightKind::Selection),
        );
        assert_eq!(s.fg, Some(theme.syntax_keyword));
        assert_eq!(s.bg, Some(theme.selection_bg));
    }

    #[test]
    fn renders_rust_syntax_colors_and_composes_visual_selection_and_search() {
        let buf = VixBuffer::from_text(
            "fn main() { let s = \"hi\"; }",
            Some(PathBuf::from("main.rs")),
        );
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = false;

        #[cfg(feature = "syntax")]
        state.dispatch(vix_core::Command::SetSyntax(Some(true)));
        state.ensure_syntax_ready();

        let theme = Theme::default();
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 60, 10);

        #[cfg(feature = "syntax")]
        {
            let mut x_f = 0;
            let mut x_m = 0;
            let mut x_quote = 0;
            for x in 0..60 {
                let sym = buffer.cell((x, 1)).unwrap().symbol();
                if sym == "f" && x_f == 0 {
                    x_f = x;
                }
                if sym == "m" && x_m == 0 {
                    x_m = x;
                }
                if sym == "\"" && x_quote == 0 {
                    x_quote = x;
                }
            }

            let cell_f = buffer.cell((x_f, 1)).unwrap();
            let cell_m = buffer.cell((x_m, 1)).unwrap();
            let cell_quote = buffer.cell((x_quote, 1)).unwrap();

            assert_eq!(cell_f.fg, theme.syntax_keyword);
            assert_eq!(cell_m.fg, theme.syntax_function);
            assert_eq!(cell_quote.fg, theme.syntax_string);
        }

        // Enter Visual mode selecting "fn"
        state.dispatch(Command::EnterVisual(vix_core::command::VisualKind::Char));
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });

        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 60, 10);

        #[cfg(feature = "syntax")]
        {
            let mut x_f = 0;
            for x in 0..60 {
                if buffer.cell((x, 1)).unwrap().symbol() == "f" {
                    x_f = x;
                    break;
                }
            }
            let cell_f = buffer.cell((x_f, 1)).unwrap(); // 'f'
            assert_eq!(cell_f.fg, theme.syntax_keyword);
            assert_eq!(cell_f.bg, theme.selection_bg);
        }

        // Turn off syntax
        state.dispatch(Command::CommandPushChar('s'));
        state.dispatch(Command::CommandPushChar('y'));
        state.dispatch(Command::CommandPushChar('n'));
        state.dispatch(Command::CommandPushChar('t'));
        state.dispatch(Command::CommandPushChar('a'));
        state.dispatch(Command::CommandPushChar('x'));
        state.dispatch(Command::CommandPushChar(' '));
        state.dispatch(Command::CommandPushChar('o'));
        state.dispatch(Command::CommandPushChar('f'));
        state.dispatch(Command::CommandPushChar('f'));
        state.dispatch(Command::ExecuteExCommand("syntax off".to_string()));

        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 60, 10);

        #[cfg(feature = "syntax")]
        {
            let mut x_f = 0;
            for x in 0..60 {
                if buffer.cell((x, 1)).unwrap().symbol() == "f" {
                    x_f = x;
                    break;
                }
            }
            let cell_f = buffer.cell((x_f, 1)).unwrap(); // 'f'
            assert_eq!(cell_f.fg, theme.fg_primary);
        }
    }

    #[test]
    fn test_soft_wrap_rendering_with_continuation_gutter_and_cursor() {
        use vix_core::command::Direction;
        let text = format!("{}Z", "a".repeat(60));
        let buf = VixBuffer::from_text(&text, None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = true;

        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 40, 10));
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 60,
        });
        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 40, 10));

        let (buffer, cursor) = render_to_buffer_and_cursor(&mut state, 40, 10);
        let (cx, cy) = cursor.unwrap();

        let mut r1_gutter_1 = false;
        let mut r1_gutter_pipe = false;
        let mut r1_text_a = false;
        for c in 0..5 {
            let sym = buffer.cell((c, 1)).unwrap().symbol();
            if sym.contains('1') {
                r1_gutter_1 = true;
            }
            if sym == "│" {
                r1_gutter_pipe = true;
            }
        }
        for c in 5..15 {
            if buffer.cell((c, 1)).unwrap().symbol() == "a" {
                r1_text_a = true;
            }
        }
        assert!(r1_gutter_1, "Row 1 gutter contains '1'");
        assert!(!r1_gutter_pipe, "Row 1 gutter is pipe-free");
        assert!(r1_text_a, "Row 1 text starts with 'aaa...'");

        let mut r2_gutter_pipe = false;
        let mut r2_gutter_digit = false;
        let mut r2_gutter_tilde = false;
        let mut r2_text_wrapped = false;
        for c in 0..5 {
            let sym = buffer.cell((c, 2)).unwrap().symbol();
            if sym == "│" {
                r2_gutter_pipe = true;
            }
            if sym.chars().any(|ch| ch.is_ascii_digit()) {
                r2_gutter_digit = true;
            }
            if sym == "~" {
                r2_gutter_tilde = true;
            }
        }
        for c in 5..15 {
            let sym = buffer.cell((c, 2)).unwrap().symbol();
            if sym == "a" || sym == "Z" {
                r2_text_wrapped = true;
            }
        }
        assert!(!r2_gutter_pipe, "Row 2 continuation gutter is pipe-free");
        assert!(!r2_gutter_digit, "Row 2 gutter NO digit");
        assert!(!r2_gutter_tilde, "Row 2 gutter NO '~'");
        assert!(r2_text_wrapped, "Row 2 text contains wrapped chars");

        let mut r3_gutter_tilde = false;
        for c in 0..5 {
            let sym = buffer.cell((c, 3)).unwrap().symbol();
            if sym == "~" {
                r3_gutter_tilde = true;
            }
        }
        assert!(r3_gutter_tilde, "Row 3 gutter contains '~'");

        assert_eq!(cy, 2, "Returned cursor cy should be screen row 2");
        assert_eq!(cx, 30, "Returned cursor cx should be exact expected_col");
    }

    #[test]
    fn test_live_colorscheme_catppuccin_mocha() {
        let buf = VixBuffer::from_text("fn main() {}", Some(std::path::PathBuf::from("main.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        state.theme_name = "catppuccin-mocha".to_string();

        #[cfg(feature = "syntax")]
        state.dispatch(vix_core::Command::SetSyntax(Some(true)));
        state.ensure_syntax_ready();

        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 60, 10);

        let mut found_lavender_mode = false;
        let expected_accent_fg = ratatui::style::Color::Rgb(180, 190, 254);

        for col in 0..60 {
            if buffer.cell((col, 8)).unwrap().fg == expected_accent_fg {
                found_lavender_mode = true;
                break;
            }
        }
        assert!(
            found_lavender_mode,
            "Expected Lavender mode label for catppuccin-mocha normal mode"
        );

        #[cfg(feature = "syntax")]
        {
            let mut found_mauve_fn = false;
            let expected_keyword_fg = ratatui::style::Color::Rgb(203, 166, 247);

            for col in 0..60 {
                let cell = buffer.cell((col, 1)).unwrap();
                if cell.symbol() == "f" && cell.fg == expected_keyword_fg {
                    found_mauve_fn = true;
                    break;
                }
            }
            assert!(found_mauve_fn, "Expected Mauve 'fn' keyword");
        }
    }

    #[test]
    fn test_nowrap_switches_back_to_horizontal_scrolling() {
        let buf = VixBuffer::from_text(
            "This is a very long line that should wrap across multiple rows in the terminal viewport.",
            None,
        );
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.wrap = true;
        state.wrap = false;
        let (buffer, cursor) = render_to_buffer_and_cursor(&mut state, 20, 10);
        let (cx, cy) = cursor.unwrap();
        assert_eq!(
            cy, 1,
            "Cursor should be on the first text row (y=1 due to border)"
        );
    }

    #[test]
    fn test_git_paired_workbench_rendering() {
        let buf = VixBuffer::from_text("", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        state.mode = Mode::GitSidebar;
        state.git.active = true;
        state.sidebar = vix_core::SidebarKind::Git;
        state.git.branch = "main".to_string();

        use vix_core::{
            DiffDisplayRow, DiffDisplayRowKind, DiffLineKind, GitDiffFile, GitDiffLine,
            GitFileEntry, GitHunk, GitSection, GitSidebarItem,
        };

        state.git.sidebar_items = vec![
            GitSidebarItem::Header {
                title: "Staged".to_string(),
                count: 1,
                section: GitSection::Staged,
            },
            GitSidebarItem::File(GitFileEntry {
                path: "src/main.rs".to_string(),
                status_char: 'M',
                section: GitSection::Staged,
            }),
        ];

        let diff_file = GitDiffFile {
            path: "src/main.rs".to_string(),
            old_path: None,
            section: GitSection::Staged,
            raw_header_lines: vec![],
            additions: 1,
            deletions: 1,
            is_binary: false,
            hunks: vec![GitHunk {
                header: "@@ -1,1 +1,1 @@".to_string(),
                old_start: 1,
                old_count: 1,
                new_start: 1,
                new_count: 1,
                lines: vec![
                    GitDiffLine {
                        kind: DiffLineKind::Removed,
                        old_line: Some(1),
                        new_line: None,
                        text: "-old".to_string(),
                    },
                    GitDiffLine {
                        kind: DiffLineKind::Added,
                        old_line: None,
                        new_line: Some(1),
                        text: "+new".to_string(),
                    },
                ],
            }],
        };
        state.git.diff_files = vec![diff_file];

        state.git.diff_rows = vec![
            DiffDisplayRow {
                kind: DiffDisplayRowKind::FileHeader { file_idx: 0 },
                path: "src/main.rs".to_string(),
                section: GitSection::Staged,
                old_line: None,
                new_line: None,
            },
            DiffDisplayRow {
                kind: DiffDisplayRowKind::HunkHeader {
                    file_idx: 0,
                    hunk_idx: 0,
                },
                path: "src/main.rs".to_string(),
                section: GitSection::Staged,
                old_line: None,
                new_line: None,
            },
            DiffDisplayRow {
                kind: DiffDisplayRowKind::Line {
                    file_idx: 0,
                    hunk_idx: 0,
                    line_idx: 0,
                },
                path: "src/main.rs".to_string(),
                section: GitSection::Staged,
                old_line: Some(1),
                new_line: None,
            },
            DiffDisplayRow {
                kind: DiffDisplayRowKind::Line {
                    file_idx: 0,
                    hunk_idx: 0,
                    line_idx: 1,
                },
                path: "src/main.rs".to_string(),
                section: GitSection::Staged,
                old_line: None,
                new_line: Some(1),
            },
        ];

        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 80, 24));
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 80, 24);

        let mut found_sidebar_title = false;
        let mut found_staged = false;
        let mut found_file = false;
        let mut found_diff_title = false;
        let mut found_file_banner = false;
        let mut found_hunk = false;
        let mut found_old = false;
        let mut found_new = false;
        let mut found_status_pill = false;
        let mut found_status_branch = false;

        for y in 0..24 {
            let row = (0..80)
                .map(|x| buffer.cell((x, y)).unwrap().symbol())
                .collect::<String>();
            if row.contains("changes · tab commits") {
                found_sidebar_title = true;
            }
            if row.contains("Staged (1)") {
                found_staged = true;
            }
            if row.contains("M ") && row.contains("main.rs") {
                found_file = true;
            }
            if row.contains("Continuous Diff") {
                found_diff_title = true;
            }
            if row.contains(" ━━ src/main.rs (+1 -1) [Staged] ━━") {
                found_file_banner = true;
            }
            if row.contains("@@ -1,1 +1,1 @@") {
                found_hunk = true;
            }
            if row.contains("   1       - -old") {
                found_old = true;
            }
            if row.contains("        1  + +new") {
                found_new = true;
            }
            if row.contains(" GIT ") || row.contains(" GIT DIFF ") {
                found_status_pill = true;
            }
            if row.contains("main") {
                found_status_branch = true;
            }
        }

        assert!(found_sidebar_title);
        assert!(found_staged);
        assert!(found_file);
        assert!(found_diff_title);
        assert!(found_file_banner);
        assert!(found_hunk);
        assert!(found_old);
        assert!(found_new);
        assert!(found_status_pill);
        assert!(found_status_branch);
    }

    #[test]
    fn test_git_popups_and_tiny_terminal() {
        let buf = VixBuffer::from_text("", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        state.mode = Mode::GitSidebar;
        state.git.active = true;
        state.sidebar = vix_core::SidebarKind::Git;

        use vix_core::prompt::PromptState;
        use vix_core::{GitDiscardTarget, GitPrompt, GitPromptKind, GitSection};

        let mut prompt = PromptState::default();
        prompt.open("my msg");
        state.git.prompt = Some(GitPrompt {
            kind: GitPromptKind::Commit,
            prompt,
        });

        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 80, 24));
        let (buffer, cursor) = render_to_buffer_and_cursor(&mut state, 80, 24);

        let mut found_commit = false;
        for y in 0..24 {
            let row = (0..80)
                .map(|x| buffer.cell((x, y)).unwrap().symbol())
                .collect::<String>();
            if row.contains(" Git Commit ") {
                found_commit = true;
            }
            if row.contains("my msg") {
                found_commit = true;
            } // simplistic
        }
        assert!(found_commit);
        assert!(cursor.is_some());

        state.git.prompt = Some(GitPrompt {
            kind: GitPromptKind::Discard(GitDiscardTarget::File {
                path: "src/main.rs".to_string(),
                section: GitSection::Staged,
            }),
            prompt: PromptState::default(),
        });

        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 80, 24));
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 80, 24);

        let mut found_discard = false;
        for y in 0..24 {
            let row = (0..80)
                .map(|x| buffer.cell((x, y)).unwrap().symbol())
                .collect::<String>();
            if row.contains(" Confirm Discard ") {
                found_discard = true;
            }
        }
        assert!(found_discard);

        // Tiny terminal safety
        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 16, 8));
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 16, 8); // Should not panic

        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 8, 4));
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 8, 4); // Should not panic
    }

    #[test]
    fn test_git_comments_rendering() {
        let buf = VixBuffer::from_text("", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.icon_style = "ascii".to_string();

        state.mode = Mode::GitDiff;
        state.git.active = true;
        state.sidebar = vix_core::SidebarKind::Git;

        use vix_core::{GitPrompt, GitPromptKind, ReviewSide, prompt::PromptState};
        state.git.review.add(
            "foo.rs".to_string(),
            10,
            ReviewSide::New,
            "fn bar()".to_string(),
            "alice".to_string(),
            "Fix this".to_string(),
        );

        state.git.diff_files.push(vix_core::GitDiffFile {
            path: "foo.rs".to_string(),
            old_path: None,
            section: vix_core::GitSection::Staged,
            raw_header_lines: vec![],
            additions: 1,
            deletions: 1,
            hunks: vec![],
            is_binary: false,
        });
        state.git.sidebar_items = vec![vix_core::GitSidebarItem::File(vix_core::GitFileEntry {
            path: "foo.rs".to_string(),
            status_char: 'M',
            section: vix_core::GitSection::Staged,
        })];
        state.git.diff_rows.push(vix_core::DiffDisplayRow {
            kind: vix_core::DiffDisplayRowKind::Comment { comment_id: 1 },
            path: "foo.rs".to_string(),
            section: vix_core::GitSection::Staged,
            old_line: None,
            new_line: Some(10),
        });

        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 100, 24));
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 100, 24);

        let mut found_badge = false;
        let mut found_title = false;
        let mut found_strip = false;
        for y in 0..24 {
            let row = (0..100)
                .map(|x| buffer.cell((x, y)).unwrap().symbol())
                .collect::<String>();
            if row.contains("[1]") {
                found_badge = true;
            }
            if row.contains("1 comment") {
                found_title = true;
            }
            if row.contains("#1 [alice] Fix this") {
                found_strip = true;
            }
        }
        assert!(found_badge);
        assert!(found_title);
        assert!(found_strip);

        let mut prompt = PromptState::default();
        prompt.open("hello");
        state.git.prompt = Some(GitPrompt {
            kind: GitPromptKind::AddComment {
                file: "foo.rs".to_string(),
                line: 10,
                side: ReviewSide::New,
                line_text: "".to_string(),
            },
            prompt: prompt.clone(),
        });
        let (buffer, cursor) = render_to_buffer_and_cursor(&mut state, 80, 24);
        assert!(cursor.is_some());
        let mut found_add = false;
        for y in 0..24 {
            let row = (0..80)
                .map(|x| buffer.cell((x, y)).unwrap().symbol())
                .collect::<String>();
            if row.contains(" Add Review Comment (foo.rs:10) ") {
                found_add = true;
            }
        }
        assert!(found_add);

        state.git.prompt = Some(GitPrompt {
            kind: GitPromptKind::EditComment { comment_id: 1 },
            prompt: prompt.clone(),
        });
        let (buffer, cursor) = render_to_buffer_and_cursor(&mut state, 80, 24);
        assert!(cursor.is_some());
        let mut found_edit = false;
        for y in 0..24 {
            let row = (0..80)
                .map(|x| buffer.cell((x, y)).unwrap().symbol())
                .collect::<String>();
            if row.contains(" Edit Review Comment #1 ") {
                found_edit = true;
            }
        }
        assert!(found_edit);

        state.git.prompt = Some(GitPrompt {
            kind: GitPromptKind::DeleteComment { comment_id: 1 },
            prompt,
        });
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 80, 24);
        let mut found_del = false;
        for y in 0..24 {
            let row = (0..80)
                .map(|x| buffer.cell((x, y)).unwrap().symbol())
                .collect::<String>();
            if row.contains(" Delete Comment #1? ") {
                found_del = true;
            }
        }
        assert!(found_del);

        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 16, 8));
        let _ = render_to_buffer_and_cursor(&mut state, 16, 8);
        let _ = render_to_buffer_and_cursor(&mut state, 8, 4);
    }

    #[test]
    fn test_render_theme_picker_title_and_hint() {
        let buf = VixBuffer::from_text("fn main() {}\n", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.dispatch(Command::SetTheme(None));
        assert_eq!(state.mode, Mode::Picker);

        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 100, 30);
        let rows: Vec<String> = (0..30)
            .map(|y| {
                (0..100)
                    .map(|x| buffer.cell((x, y)).unwrap().symbol())
                    .collect::<String>()
            })
            .collect();
        let joined = rows.join("\n");
        assert!(
            joined.contains("Themes (6/6)"),
            "expected Themes title in rendered picker:\n{joined}"
        );
        assert!(
            joined.contains("↵ apply   ctrl+s save to ~/.vixrc   esc cancel"),
            "expected bottom hint in rendered theme picker:\n{joined}"
        );
    }

    #[test]
    fn test_render_language_picker_title() {
        let buf = VixBuffer::from_text("fn main() {}\n", Some(PathBuf::from("main.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.dispatch(Command::SetLanguage(None));
        assert_eq!(state.mode, Mode::Picker);

        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 100, 30);
        let rows: Vec<String> = (0..30)
            .map(|y| {
                (0..100)
                    .map(|x| buffer.cell((x, y)).unwrap().symbol())
                    .collect::<String>()
            })
            .collect();
        let joined = rows.join("\n");
        let total = vix_core::ALL_LANGUAGE_NAMES.len() + 2;
        assert!(
            joined.contains(&format!(" Language / Syntax ({total}/{total}) ")),
            "expected Language / Syntax title in rendered picker:\n{joined}"
        );
    }

    #[test]
    fn test_render_tabline_opt_in_multi_buffer_and_truncation() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("vix_tui_tabline_tabs_{ts}"));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let main_path = dir.join("src/main.rs");
        let lib_path = dir.join("src/lib.rs");
        std::fs::write(&main_path, "fn main() {}\n").unwrap();
        std::fs::write(&lib_path, "pub fn helper() {}\n").unwrap();

        let (buf1, _) = VixBuffer::open_or_new(&main_path).unwrap();
        let config = Config {
            icons: "ascii".to_string(),
            ..Config::default()
        };
        let mut state = AppState::new_in(dir.clone(), vec![buf1], &config);
        state.dispatch(Command::TabNew {
            path: Some(lib_path),
        });
        state.dispatch(Command::TabNew { path: None });
        state.dispatch(Command::SelectTabByIndex(1));
        let theme = Theme::default();

        // Default: tabline is ON (Spec §5.1) — toggling tabline OFF renders borderless code at row 0
        assert!(state.tabline);
        state.tabline = false;
        let (buf_off, _) = render_to_buffer_and_cursor(&mut state, 80, 12);
        let row0_off = get_line(&buf_off, 0);
        assert!(
            row0_off.starts_with("  1  fn main() {}"),
            "expected borderless code on row 0 when tabline is off, got: {row0_off:?}"
        );
        assert!(!row0_off.contains("lib.rs"));

        // Enable tabline and mark active buffer dirty
        state.tabline = true;
        state.dispatch(Command::EnterInsertMode(
            vix_core::InsertPosition::BeforeCursor,
        ));
        state.dispatch(Command::InsertChar('x'));
        state.dispatch(Command::ExitInsertMode);

        let (buf_on, _) = render_to_buffer_and_cursor(&mut state, 80, 12);
        let row0_on = get_line(&buf_on, 0);
        let row1_on = get_line(&buf_on, 1);

        assert!(
            row0_on.contains("main.rs *"),
            "expected dirty active basename in tabline: {row0_on:?}"
        );
        assert!(
            row0_on.contains("lib.rs"),
            "expected second tab basename in tabline: {row0_on:?}"
        );
        assert!(
            row0_on.contains("[No Name]"),
            "expected unnamed tab label in tabline: {row0_on:?}"
        );
        assert!(
            !row0_on.contains('│') && !row0_on.contains('|'),
            "tabline must contain zero pipe separators: {row0_on:?}"
        );
        assert!(
            !row0_on.contains("src/"),
            "tabline should use compact basenames without directory prefix: {row0_on:?}"
        );
        assert!(
            row1_on.starts_with("  1  xfn main() {}"),
            "expected borderless code shifted to row 1 when tabline is on, got: {row1_on:?}"
        );

        // Active tab styling: flush bg_base surface fill, fg_primary foreground, BOLD
        let active_x = (0..80u16)
            .find(|&x| buf_on.cell((x, 0)).unwrap().bg == theme.bg_base)
            .expect("active tab must use flush bg_base");
        let active_cell = buf_on.cell((active_x + 2, 0)).unwrap();
        assert_eq!(active_cell.bg, theme.bg_base);
        assert_eq!(active_cell.fg, theme.fg_primary);
        assert!(active_cell.modifier.contains(Modifier::BOLD));

        // Nerd icon style renders cleanly too (`•` dirty dot)
        state.icon_style = "nerd".to_string();
        let (buf_nerd, _) = render_to_buffer_and_cursor(&mut state, 80, 12);
        let row0_nerd = get_line(&buf_nerd, 0);
        assert!(row0_nerd.contains("main.rs •"), "got {row0_nerd:?}");
        assert!(row0_nerd.contains("lib.rs"));

        // Narrow terminal truncates cleanly with ellipsis and never panics
        let (buf_narrow, _) = render_to_buffer_and_cursor(&mut state, 12, 8);
        let row0_narrow = get_line(&buf_narrow, 0);
        assert!(
            row0_narrow.trim_end().ends_with('…'),
            "expected narrow tabline to truncate with ellipsis: {row0_narrow:?}"
        );

        // Tiny dimensions never panic
        let _ = render_to_buffer_and_cursor(&mut state, 1, 4);
        let _ = render_to_buffer_and_cursor(&mut state, 2, 4);
        let _ = render_to_buffer_and_cursor(&mut state, 10, 3);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_git_comment_input_popup_soft_wraps_and_tracks_cursor() {
        let buf = VixBuffer::from_text("", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.mode = Mode::GitDiff;
        state.git.active = true;
        state.sidebar = vix_core::SidebarKind::Git;

        use vix_core::prompt::PromptState;
        use vix_core::{GitPrompt, GitPromptKind, ReviewSide};

        let long_comment = "This is a deliberately long review comment written to verify that soft wrapping splits the text neatly across multiple visual rows inside the popup without any truncation or cursor drift.";
        let mut prompt = PromptState::default();
        prompt.open(long_comment);

        state.git.prompt = Some(GitPrompt {
            kind: GitPromptKind::AddComment {
                file: "src/lib.rs".to_string(),
                line: 42,
                side: ReviewSide::New,
                line_text: "+let x = 1;".to_string(),
            },
            prompt,
        });

        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 80, 24));
        let (buffer, cursor) = render_to_buffer_and_cursor(&mut state, 80, 24);

        let rows: Vec<String> = (0..24)
            .map(|y| {
                (0..80)
                    .map(|x| buffer.cell((x, y)).unwrap().symbol())
                    .collect::<String>()
            })
            .collect();

        // Bottom hint is rendered
        assert!(
            rows.iter().any(|r| r.contains("↵ save   esc cancel")),
            "expected comment popup bottom hint in rows: {rows:?}"
        );
        // First part and final word both appear on distinct wrapped rows
        let first_row = rows
            .iter()
            .position(|r| r.contains("deliberately long"))
            .expect("first line of wrapped comment should be rendered");
        let last_row = rows
            .iter()
            .position(|r| r.contains("cursor drift."))
            .expect("final words of wrapped comment should be rendered without truncation");
        assert!(
            last_row > first_row,
            "expected comment input to wrap across multiple rows (first={first_row}, last={last_row})"
        );

        // Terminal cursor is on the last wrapped row!
        let pos = cursor.expect("comment popup must place terminal cursor");
        assert_eq!(
            pos.1 as usize, last_row,
            "expected cursor on wrapped row {last_row}, got {}",
            pos.1
        );

        // Moving cursor to Home puts terminal cursor back on first_row
        state.git.prompt.as_mut().unwrap().prompt.move_home();
        let (_, home_cursor) = render_to_buffer_and_cursor(&mut state, 80, 24);
        assert_eq!(home_cursor.unwrap().1 as usize, first_row);

        // Very long text exceeding popup height scrolls vertically without panic
        let huge = "word ".repeat(200);
        state.git.prompt.as_mut().unwrap().prompt.open(&huge);
        let (_, huge_cursor) = render_to_buffer_and_cursor(&mut state, 80, 24);
        assert!(huge_cursor.is_some());

        // Multibyte CJK + tiny terminal safety (zero panic)
        state
            .git
            .prompt
            .as_mut()
            .unwrap()
            .prompt
            .open("这是一个非常长的中文评论测试自动换行与光标定位");
        let (_, cjk_cursor) = render_to_buffer_and_cursor(&mut state, 14, 6);
        assert!(cjk_cursor.is_some());
    }

    #[test]
    fn test_git_diff_comment_soft_wraps_and_keeps_bottom_cursor_visible() {
        let buf = VixBuffer::from_text("", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.icon_style = "ascii".to_string();
        state.mode = Mode::GitDiff;
        state.git.active = true;
        state.sidebar = vix_core::SidebarKind::Git;

        use vix_core::{
            DiffDisplayRow, DiffDisplayRowKind, DiffLineKind, GitDiffFile, GitDiffLine, GitHunk,
            GitSection, ReviewSide,
        };

        let long_body = "Please refactor this parser loop so every edge case with multibyte characters and trailing separators is handled cleanly without truncation marker anywhere.";
        state.git.review.add(
            "src/parser.rs".to_string(),
            1,
            ReviewSide::New,
            "+fn parse() {}".to_string(),
            "reviewer".to_string(),
            long_body.to_string(),
        );

        let mut hunk_lines = Vec::new();
        for i in 1..=10 {
            hunk_lines.push(GitDiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(i),
                text: format!("+line_marker_{}", i),
            });
        }
        state.git.diff_files.push(GitDiffFile {
            path: "src/parser.rs".to_string(),
            old_path: None,
            section: GitSection::Unstaged,
            raw_header_lines: vec![],
            additions: 10,
            deletions: 0,
            hunks: vec![GitHunk {
                header: "@@ -0,0 +1,10 @@".to_string(),
                old_start: 0,
                old_count: 0,
                new_start: 1,
                new_count: 10,
                lines: hunk_lines,
            }],
            is_binary: false,
        });

        let mut rows = vec![
            DiffDisplayRow {
                kind: DiffDisplayRowKind::FileHeader { file_idx: 0 },
                path: "src/parser.rs".to_string(),
                section: GitSection::Unstaged,
                old_line: None,
                new_line: None,
            },
            DiffDisplayRow {
                kind: DiffDisplayRowKind::HunkHeader {
                    file_idx: 0,
                    hunk_idx: 0,
                },
                path: "src/parser.rs".to_string(),
                section: GitSection::Unstaged,
                old_line: None,
                new_line: None,
            },
            DiffDisplayRow {
                kind: DiffDisplayRowKind::Line {
                    file_idx: 0,
                    hunk_idx: 0,
                    line_idx: 0,
                },
                path: "src/parser.rs".to_string(),
                section: GitSection::Unstaged,
                old_line: None,
                new_line: Some(1),
            },
            DiffDisplayRow {
                kind: DiffDisplayRowKind::Comment { comment_id: 1 },
                path: "src/parser.rs".to_string(),
                section: GitSection::Unstaged,
                old_line: None,
                new_line: None,
            },
        ];
        for i in 1..10 {
            rows.push(DiffDisplayRow {
                kind: DiffDisplayRowKind::Line {
                    file_idx: 0,
                    hunk_idx: 0,
                    line_idx: i,
                },
                path: "src/parser.rs".to_string(),
                section: GitSection::Unstaged,
                old_line: None,
                new_line: Some(i + 1),
            });
        }
        state.git.diff_rows = rows;
        state.git.diff_scroll = 0;
        state.git.diff_cursor = 3; // cursor on comment

        // Render at 80x20: sidebar is 30 cols, diff pane is 50 cols (inner width 48, inner height 16)
        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 80, 20));
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 80, 20);
        let screen: Vec<String> = (0..20)
            .map(|y| {
                (0..80)
                    .map(|x| buffer.cell((x, y)).unwrap().symbol())
                    .collect::<String>()
            })
            .collect();

        // Comment wraps across multiple visual rows with continuation gutter and ZERO ellipsis truncation
        // (28-col docked sidebar -> diff workspace starts at col 28; row 19 is command hint bar)
        let joined_diff: String = screen[1..18]
            .iter()
            .map(|r| r.chars().skip(28).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            joined_diff.contains("#1 [reviewer]"),
            "missing comment header"
        );
        assert!(
            joined_diff.contains("without truncation marker")
                || (joined_diff.contains("without") && joined_diff.contains("truncation marker")),
            "missing tail of wrapped comment: {joined_diff}"
        );
        assert!(
            joined_diff.contains("anywhere."),
            "missing final word of wrapped comment: {joined_diff}"
        );
        assert!(
            !joined_diff.contains('…'),
            "comment must not be truncated with ellipsis: {joined_diff}"
        );
        assert!(
            joined_diff.contains("          |   "),
            "continuation rows must align after gutter margin: {joined_diff}"
        );

        // Now place cursor on the very last logical row (row 12 = line_marker_10) while diff_scroll stays 0!
        state.git.diff_scroll = 0;
        state.git.diff_cursor = state.git.diff_rows.len() - 1;
        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 80, 14));
        let (buf2, _) = render_to_buffer_and_cursor(&mut state, 80, 14);
        let found_last_cursor_row = (0..14).any(|y| {
            let row: String = (28..80)
                .map(|x| buf2.cell((x, y)).unwrap().symbol())
                .collect();
            row.contains("line_marker_10")
        });
        assert!(
            found_last_cursor_row,
            "cursor row near bottom must stay visible when preceding comments wrap onto extra rows"
        );
    }

    #[test]
    fn test_git_commits_view_rendering() {
        let buf = VixBuffer::from_text("", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.mode = Mode::GitSidebar;
        state.git.active = true;
        state.sidebar = vix_core::SidebarKind::Git;
        state.git.view_mode = vix_core::GitViewMode::Commits;
        state.git.commits = vec![vix_core::GitCommitEntry {
            sha: "abc1234567890".to_string(),
            short_sha: "abc1234".to_string(),
            subject: "feat: add parser".to_string(),
            author: "Alice".to_string(),
            date: "1 hour ago".to_string(),
        }];
        state.git.commit_selected = 0;
        state.git.total_additions = 2;
        state.git.total_deletions = 1;
        state.git.diff_files = vec![vix_core::GitDiffFile {
            path: "src/parser.rs".to_string(),
            old_path: None,
            section: vix_core::GitSection::Committed,
            raw_header_lines: vec![],
            additions: 2,
            deletions: 1,
            hunks: vec![],
            is_binary: false,
        }];
        state.git.diff_rows = vec![vix_core::DiffDisplayRow {
            kind: vix_core::DiffDisplayRowKind::FileHeader { file_idx: 0 },
            path: "src/parser.rs".to_string(),
            section: vix_core::GitSection::Committed,
            old_line: None,
            new_line: None,
        }];

        crate::terminal::sync_viewport(&mut state, ratatui::layout::Rect::new(0, 0, 100, 24));
        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 100, 24);
        let rows: Vec<String> = (0..24)
            .map(|y| {
                (0..100)
                    .map(|x| buffer.cell((x, y)).unwrap().symbol())
                    .collect::<String>()
            })
            .collect();

        assert!(
            rows.iter().any(|r| r.contains("commits · tab changes")),
            "expected Commits sidebar subheader: {rows:?}"
        );
        assert!(
            rows.iter().any(|r| r.contains("abc1234")),
            "expected commit short sha in sidebar: {rows:?}"
        );
        assert!(
            rows.iter()
                .any(|r| r.contains("Commit abc1234: feat: add parser (+2 -1)")),
            "expected commit diff pane title: {rows:?}"
        );
        assert!(
            rows.iter().any(|r| r.contains("[Commit abc1234]")),
            "expected [Commit <short_sha>] header badge: {rows:?}"
        );
    }

    #[test]
    fn test_matching_bracket_highlight_non_wrapped_and_wrapped() {
        let theme = Theme::default();

        // 1. Non-wrapped (wrap = false), single-line & multi-line brackets + unrelated bracket
        let buf = VixBuffer::from_text("fn f(a) {\n  let x = [1];\n}", None);
        let config = Config {
            wrap: false,
            ..Default::default()
        };
        let mut state = AppState::new(buf, &config);
        state.mode = Mode::Normal;
        state.cursor.line = 0;
        state.cursor.col = 8; // on '{' -> partner is '}' at (2, 0)

        let area = Rect::new(0, 0, 40, 12);
        crate::terminal::sync_viewport(&mut state, area);
        let (rendered, _) = render_to_buffer_and_cursor(&mut state, 40, 12);

        let ws = compute_workspace_areas_full(area, false, state.tabline).workspace;
        let pane_inner = compute_pane_layout(ws, 3);
        let tx = pane_inner.text.x;
        let ty = pane_inner.text.y;

        let open_cell = rendered.cell((tx + 8, ty)).unwrap();
        assert_eq!(open_cell.symbol(), "{");
        assert_eq!(open_cell.fg, theme.match_paren_fg);
        assert_eq!(open_cell.bg, theme.match_paren_bg);
        assert!(open_cell.modifier.contains(Modifier::BOLD));
        assert!(open_cell.modifier.contains(Modifier::UNDERLINED));

        let close_cell = rendered.cell((tx, ty + 2)).unwrap();
        assert_eq!(close_cell.symbol(), "}");
        assert_eq!(close_cell.fg, theme.match_paren_fg);
        assert_eq!(close_cell.bg, theme.match_paren_bg);
        assert!(close_cell.modifier.contains(Modifier::BOLD));
        assert!(close_cell.modifier.contains(Modifier::UNDERLINED));

        // Unrelated '(' at (0, 4) must NOT receive match_paren_bg
        let unrelated_cell = rendered.cell((tx + 4, ty)).unwrap();
        assert_eq!(unrelated_cell.symbol(), "(");
        assert_ne!(unrelated_cell.bg, theme.match_paren_bg);

        // 2. Non-wrapped with horizontal scroll (left_col > 0)
        state.cursor.line = 0;
        state.cursor.col = 4; // '(' at col 4, ')' at col 6
        state.viewport.left_col = 3; // screen col for '(' is 1, ')' is 3
        let (scrolled, _) = render_to_buffer_and_cursor(&mut state, 40, 12);
        let s_open = scrolled.cell((tx + 1, ty)).unwrap();
        assert_eq!(s_open.symbol(), "(");
        assert_eq!(s_open.bg, theme.match_paren_bg);
        let s_close = scrolled.cell((tx + 3, ty)).unwrap();
        assert_eq!(s_close.symbol(), ")");
        assert_eq!(s_close.bg, theme.match_paren_bg);

        // 3. Wrapped (wrap = true): long line wrapping '(' on sub-row 0 and ')' on sub-row 1
        let wrapped_text = "(abcdefghijklmno)";
        let buf_w = VixBuffer::from_text(wrapped_text, None);
        let config_w = Config {
            wrap: true,
            ..Default::default()
        };
        let mut state_w = AppState::new(buf_w, &config_w);
        state_w.mode = Mode::Insert;
        state_w.cursor.line = 0;
        state_w.cursor.col = wrapped_text.len(); // right after ')' in Insert mode

        // Total width 20: border 2, gutter 6 (" 1 │ " -> 5 or 6), text width ~12 so 17 chars wrap onto 2 rows
        let area_w = Rect::new(0, 0, 20, 10);
        crate::terminal::sync_viewport(&mut state_w, area_w);
        let ws_w = compute_workspace_areas_full(area_w, false, state_w.tabline).workspace;
        let pane_w = compute_pane_layout(ws_w, 1);
        let text_w = pane_w.text.width as usize;
        assert!(
            text_w < wrapped_text.len(),
            "expected line to wrap; text_w={text_w}"
        );
        let (rendered_w, _) = render_to_buffer_and_cursor(&mut state_w, 20, 10);

        let w_open = rendered_w.cell((pane_w.text.x, pane_w.text.y)).unwrap();
        assert_eq!(w_open.symbol(), "(");
        assert_eq!(w_open.fg, theme.match_paren_fg);
        assert_eq!(w_open.bg, theme.match_paren_bg);
        assert!(
            w_open
                .modifier
                .contains(Modifier::BOLD | Modifier::UNDERLINED)
        );

        let (close_sub_row, close_col) =
            vix_core::wrap::cursor_visual_pos(&state_w.buffer, 0, wrapped_text.len() - 1, text_w);
        assert_eq!(close_sub_row, 1, "expected ')' to wrap to sub-row 1");
        let w_close = rendered_w
            .cell((
                pane_w.text.x + close_col as u16,
                pane_w.text.y + close_sub_row as u16,
            ))
            .unwrap();
        assert_eq!(w_close.symbol(), ")");
        assert_eq!(w_close.fg, theme.match_paren_fg);
        assert_eq!(w_close.bg, theme.match_paren_bg);
        assert!(
            w_close
                .modifier
                .contains(Modifier::BOLD | Modifier::UNDERLINED)
        );

        // 4. Active search match takes precedence over matching bracket highlight
        state_w.mode = Mode::Normal;
        state_w.cursor.col = 0;
        state_w.search.highlighted = true;
        state_w.search.matches = vec![vix_core::SearchMatch {
            line: 0,
            start_col: 0,
            end_col: 1,
        }];
        state_w.search.current_match = Some(0);
        let (rendered_search, _) = render_to_buffer_and_cursor(&mut state_w, 20, 10);
        let search_open = rendered_search
            .cell((pane_w.text.x, pane_w.text.y))
            .unwrap();
        assert_eq!(search_open.symbol(), "(");
        assert_eq!(search_open.bg, theme.search_current_bg);
        assert_ne!(search_open.bg, theme.match_paren_bg);
        // Partner ')' (not under search match) still gets match_paren highlight
        let search_close = rendered_search
            .cell((
                pane_w.text.x + close_col as u16,
                pane_w.text.y + close_sub_row as u16,
            ))
            .unwrap();
        assert_eq!(search_close.symbol(), ")");
        assert_eq!(search_close.bg, theme.match_paren_bg);

        // 5. Inactive split pane viewing same doc must NOT render match_paren highlight
        let buf_split = VixBuffer::from_text("(xy)", None);
        let mut state_split = AppState::new(buf_split, &Config::default());
        state_split.dispatch(vix_core::Command::SplitPane {
            axis: vix_core::SplitAxis::Vertical,
            path: None,
        });
        state_split.mode = Mode::Normal;
        state_split.cursor.line = 0;
        state_split.cursor.col = 0;
        let area_s = Rect::new(0, 0, 40, 10);
        crate::terminal::sync_viewport(&mut state_split, area_s);
        let (rendered_split, _) = render_to_buffer_and_cursor(&mut state_split, 40, 10);
        let mut match_paren_cells = 0usize;
        for y in 0..10 {
            for x in 0..40 {
                let c = rendered_split.cell((x, y)).unwrap();
                if c.bg == theme.match_paren_bg && matches!(c.symbol(), "(" | ")") {
                    match_paren_cells += 1;
                }
            }
        }
        assert_eq!(
            match_paren_cells, 2,
            "only the active pane's pair of brackets should have match_paren highlight"
        );
    }

    #[test]
    fn renders_live_terminal_snapshot_colors_modifiers_cursor_and_tiny_safety() {
        use ratatui::style::Color;
        use vix_core::{BufferKind, TerminalSession};

        let config = Config::default();
        let mut state = AppState::new(VixBuffer::empty(), &config);
        let mut session = TerminalSession::new_headless(38, 6, "/bin/sh", BufferKind::Terminal);
        // Write 24-bit RGB bold "A", ANSI red inverse "B", 256-indexed "C", and wide char "界"
        session
            .feed_bytes(b"\x1b[1;38;2;12;34;56mA\x1b[0;7;31mB\x1b[0;38;5;208mC\x1b[0m\xe7\x95\x8c");
        state.attach_terminal_session(session, None);
        assert_eq!(state.mode, Mode::Terminal);

        let theme = Theme::default();
        let (buf, cursor) = render_to_buffer_and_cursor(&mut state, 40, 10);

        // Status bar shows typographic TERMINAL mode label in terminal_accent on bg_mantle
        let status = get_line(&buf, 8);
        assert!(status.contains(" TERMINAL "), "status={status:?}");
        assert_eq!(buf.cell((2, 8)).unwrap().fg, theme.terminal_accent);
        assert_eq!(buf.cell((2, 8)).unwrap().bg, theme.bg_mantle);

        // Borderless inner area starts at (0, 1)
        let cell_a = buf.cell((0, 1)).unwrap();
        assert_eq!(cell_a.symbol(), "A");
        assert_eq!(cell_a.fg, Color::Rgb(12, 34, 56));
        assert!(cell_a.modifier.contains(Modifier::BOLD));

        let cell_b = buf.cell((1, 1)).unwrap();
        assert_eq!(cell_b.symbol(), "B");
        assert_eq!(cell_b.fg, Color::Red);
        assert!(cell_b.modifier.contains(Modifier::REVERSED));

        let cell_c = buf.cell((2, 1)).unwrap();
        assert_eq!(cell_c.symbol(), "C");
        assert_eq!(cell_c.fg, Color::Indexed(208));

        let cell_wide = buf.cell((3, 1)).unwrap();
        assert_eq!(cell_wide.symbol(), "界");

        // Hardware cursor placed right after '界' (A=0, B=1, C=2, 界=3..4 -> col 5, row 0 -> screen x=5, y=1)
        assert_eq!(cursor, Some((5, 1)));

        // Tiny terminal safety (must not panic)
        let _ = render_to_buffer_and_cursor(&mut state, 4, 3);
        let _ = render_to_buffer_and_cursor(&mut state, 1, 1);
    }

    #[test]
    fn renders_terminal_scrollback_mode_preserves_colors_no_gutter_badges_and_highlights() {
        use ratatui::style::Color;
        use vix_core::{BufferKind, KeyCode, KeyEvent, Modifiers, TerminalSession};

        let config = Config::default();
        let theme = Theme::default();
        let mut state = AppState::new(VixBuffer::empty(), &config);
        let mut session = TerminalSession::new_headless(68, 8, "zsh", BufferKind::Terminal);
        for i in 0..20 {
            if i == 0 {
                session.feed_bytes(b"\x1b[1;38;2;255;80;40mFIRST_RGB\x1b[0m findme\r\n");
            } else {
                session.feed_bytes(format!("line_{i:02}\r\n").as_bytes());
            }
        }
        state.attach_terminal_session(session, None);
        assert_eq!(state.mode, Mode::Terminal);
        crate::terminal::sync_viewport(&mut state, Rect::new(0, 0, 70, 12));

        // Shift+PageUp in live Mode::Terminal shows [scrolled -N] badge in status bar
        state.handle_key(KeyEvent::new(KeyCode::PageUp, Modifiers::SHIFT));
        let (buf_live_scrolled, _) = render_to_buffer_and_cursor(&mut state, 70, 12);
        let live_scrolled_status = get_line(&buf_live_scrolled, 10);
        assert!(
            live_scrolled_status.contains("[scrolled -"),
            "expected [scrolled -N] badge in live Terminal status, got: {live_scrolled_status:?}"
        );

        // Snap back to bottom and exit into Normal scrollback/copy mode
        state.handle_key(KeyEvent::new(KeyCode::PageDown, Modifiers::SHIFT));
        state.dispatch(Command::ExitTerminalMode);
        assert_eq!(state.mode, Mode::Normal);

        let (buf_bottom, cursor_bottom) = render_to_buffer_and_cursor(&mut state, 70, 12);
        let status_bottom = get_line(&buf_bottom, 10);
        assert!(
            status_bottom.contains("[SCROLLBACK · i:live]"),
            "expected scrollback badge in status, got: {status_bottom:?}"
        );
        assert!(
            cursor_bottom.is_some(),
            "expected Vi hardware cursor in Normal copy mode"
        );
        // Must NOT render the file gutter inside the terminal pane
        let inner_rows: String = (1..10)
            .map(|y| {
                (0..70)
                    .map(|x| buf_bottom.cell((x, y)).unwrap().symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !inner_rows.contains("│"),
            "terminal copy mode must NOT have a line-number gutter: {inner_rows:?}"
        );

        // Jump to top (`gg`) -> scrolled badge + RGB color preserved on row 0 + search highlight + selection highlight
        state.handle_key(KeyEvent::plain(KeyCode::Char('g')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('g')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('/')));
        for c in "findme".chars() {
            state.handle_key(KeyEvent::plain(KeyCode::Char(c)));
        }
        state.handle_key(KeyEvent::plain(KeyCode::Enter));
        let (buf_search, _) = render_to_buffer_and_cursor(&mut state, 70, 12);
        let scrolled_status = get_line(&buf_search, 10);
        assert!(
            scrolled_status.contains("[SCROLLBACK · -"),
            "expected scrolled offset badge, got: {scrolled_status:?}"
        );
        // RGB color preserved at col 0 ('F' at x=0, y=1)
        let f_cell = buf_search.cell((0, 1)).unwrap();
        assert_eq!(f_cell.symbol(), "F");
        assert_eq!(f_cell.fg, Color::Rgb(255, 80, 40));
        assert!(f_cell.modifier.contains(Modifier::BOLD));
        // Search match highlight applied on "findme" (starting at col 10 -> 'i' at x=11, y=1)
        let match_cell = buf_search.cell((11, 1)).unwrap();
        assert_eq!(match_cell.symbol(), "i");
        assert_eq!(match_cell.bg, theme.search_current_bg);
        assert_eq!(match_cell.fg, theme.search_current_fg);

        // Visual selection highlights with theme.selection_bg
        state.handle_key(KeyEvent::plain(KeyCode::Char('0')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('v')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('3')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('l')));
        let (buf_sel, _) = render_to_buffer_and_cursor(&mut state, 70, 12);
        assert_eq!(buf_sel.cell((0, 1)).unwrap().bg, theme.selection_bg);
        assert_eq!(buf_sel.cell((3, 1)).unwrap().bg, theme.selection_bg);
        state.handle_key(KeyEvent::plain(KeyCode::Esc));

        // Alt-screen copy mode shows [COPY · ALT SCREEN · i:live]
        state.terminal.as_mut().unwrap().feed_bytes(b"\x1b[?1049h");
        let (buf_alt, _) = render_to_buffer_and_cursor(&mut state, 70, 12);
        let alt_status = get_line(&buf_alt, 10);
        assert!(
            alt_status.contains("[COPY · ALT SCREEN · i:live]"),
            "expected alt-screen copy badge, got: {alt_status:?}"
        );
        state.terminal.as_mut().unwrap().feed_bytes(b"\x1b[?1049l");

        // Exited process shows [EXITED <code> · R:restart] without resume metadata
        state.terminal.as_mut().unwrap().meta.exited = Some(7);
        let (buf_exit, _) = render_to_buffer_and_cursor(&mut state, 70, 12);
        let exit_status = get_line(&buf_exit, 10);
        assert!(
            exit_status.contains("[EXITED 7 · R:restart]"),
            "expected exited restart badge, got: {exit_status:?}"
        );

        // Exited process with authenticated OSC 7577 resume metadata shows [EXITED <code> · R:resume]
        state.terminal.as_mut().unwrap().meta.resume = Some(vix_core::ResumeMetadata {
            argv: vec!["claude".into(), "--resume".into(), "sess-42".into()],
            cwd: None,
            app: Some("claude".into()),
            session_id: Some("sess-42".into()),
            updated_at: 1_700_000_000,
        });
        let (buf_resume, _) = render_to_buffer_and_cursor(&mut state, 70, 12);
        let resume_status = get_line(&buf_resume, 10);
        assert!(
            resume_status.contains("[EXITED 7 · R:resume]"),
            "expected exited resume badge, got: {resume_status:?}"
        );

        // Narrow/tiny terminal dimensions never panic with resume badges
        for (w, h) in [(0, 0), (1, 1), (4, 2), (12, 2), (20, 3)] {
            let _ = render_to_buffer_and_cursor(&mut state, w, h);
        }
    }

    #[test]
    fn renders_agents_sidebar_resumable_and_plain_exit_badges() {
        use vix_core::{BufferKind, ResumeMetadata, TerminalSession};

        let config = Config::default();
        let mut state = AppState::new(VixBuffer::from_text("code", None), &config);
        let file_doc = state.active_doc;

        let mut s_resumable = TerminalSession::new_headless(80, 24, "claude", BufferKind::Agent);
        s_resumable.meta.custom_name = Some("claude-1".to_string());
        s_resumable.meta.exited = Some(0);
        s_resumable.meta.resume = Some(ResumeMetadata {
            argv: vec!["claude".into(), "--resume".into(), "s1".into()],
            cwd: None,
            app: Some("claude".into()),
            session_id: Some("s1".into()),
            updated_at: 1_700_000_000,
        });
        state.attach_terminal_session(s_resumable, None);

        let mut s_plain = TerminalSession::new_headless(80, 24, "/bin/sh", BufferKind::Terminal);
        s_plain.meta.custom_name = Some("shell-1".to_string());
        s_plain.meta.exited = Some(2);
        state.attach_terminal_session(s_plain, None);

        state.dispatch(Command::SwitchBuffer(file_doc.0));
        state.dispatch(Command::ToggleAgentsPanel);
        assert_eq!(state.mode, Mode::AgentsSidebar);

        let (buf, _) = render_to_buffer_and_cursor(&mut state, 100, 24);
        let full = (0..24)
            .map(|y| get_line(&buf, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            full.contains("[exit 0 ↻]"),
            "expected resumable exit badge `[exit 0 ↻]`, got:\n{full}"
        );
        assert!(
            full.contains("[exit 2]"),
            "expected non-resumable exit badge `[exit 2]`, got:\n{full}"
        );
        assert!(
            !full.contains("[exit 2 ↻]"),
            "non-resumable session must not show resume glyph, got:\n{full}"
        );

        // Narrow/tiny terminal dimensions never panic with Agents sidebar open
        for (w, h) in [(0, 0), (1, 1), (8, 2), (16, 2), (24, 3)] {
            let _ = render_to_buffer_and_cursor(&mut state, w, h);
        }
    }

    #[test]
    fn renders_agents_sidebar_blocked_first_progress_headers_and_popups() {
        use vix_core::{BufferKind, TerminalSession};

        let config = Config::default();
        let mut state = AppState::new(VixBuffer::from_text("code", None), &config);
        let file_doc = state.active_doc;

        // Working agent with 42% progress
        let mut s_work = TerminalSession::new_headless(80, 24, "agy", BufferKind::Agent);
        s_work.feed_bytes(b"\x1b]7501;state=working:progress=42:msg=Running tests\x07");
        s_work.meta.title = Some("agy-worker".to_string());
        state.attach_terminal_session(s_work, None);

        // Blocked agent (should sort above Working!)
        let mut s_blocked = TerminalSession::new_headless(80, 24, "claude", BufferKind::Agent);
        s_blocked.feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=Allow rm -rf?\x07");
        s_blocked.meta.title = Some("claude-auth".to_string());
        state.attach_terminal_session(s_blocked, None);

        // Plain terminal
        let mut s_term = TerminalSession::new_headless(80, 24, "/bin/sh", BufferKind::Terminal);
        s_term.meta.title = Some("zsh".to_string());
        state.attach_terminal_session(s_term, None);

        state.dispatch(Command::SwitchBuffer(file_doc.0));
        state.dispatch(Command::ToggleAgentsPanel);
        assert_eq!(state.mode, Mode::AgentsSidebar);

        let (buf, _) = render_to_buffer_and_cursor(&mut state, 100, 24);
        let rows: Vec<String> = (0..24).map(|y| get_line(&buf, y)).collect();
        let full = rows.join("\n");

        assert!(full.contains("inbox"), "full={full}");
        assert!(full.contains("waiting for input"), "full={full}");
        assert!(full.contains("active"), "full={full}");
        assert!(full.contains("idle"), "full={full}");
        assert!(full.contains("42%"), "expected progress %, full={full}");
        assert!(full.contains("[perm]"), "full={full}");
        assert!(full.contains("Allow rm -rf?"), "full={full}");

        // Verify blocked agent appears on an earlier sidebar row than working agent (skip row 0 tabline)
        let blocked_row = rows[1..]
            .iter()
            .position(|r| r.contains("claude-auth"))
            .expect("claude-auth row")
            + 1;
        let work_row = rows[1..]
            .iter()
            .position(|r| r.contains("agy-worker"))
            .expect("agy-worker row")
            + 1;
        assert!(
            blocked_row < work_row,
            "blocked ({blocked_row}) should render above working ({work_row})"
        );

        // Test NewAgent popup rendering
        state.agents_panel.start_new_agent();
        state
            .agents_panel
            .prompt
            .as_mut()
            .unwrap()
            .prompt
            .set_input_end("claude");
        let (buf_new, cursor_new) = render_to_buffer_and_cursor(&mut state, 100, 24);
        let full_new: String = (0..24)
            .map(|y| get_line(&buf_new, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(full_new.contains("New Agent Session"), "full={full_new}");
        assert!(full_new.contains("claude"), "full={full_new}");
        assert!(cursor_new.is_some());

        // Test Rename popup rendering
        state.agents_panel.start_rename();
        let (buf_ren, cursor_ren) = render_to_buffer_and_cursor(&mut state, 100, 24);
        let full_ren: String = (0..24)
            .map(|y| get_line(&buf_ren, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(full_ren.contains("Rename Session"), "full={full_ren}");
        assert!(cursor_ren.is_some());

        // Test ConfirmKill popup rendering
        state.agents_panel.start_confirm_kill();
        let (buf_kill, _) = render_to_buffer_and_cursor(&mut state, 100, 24);
        let full_kill: String = (0..24)
            .map(|y| get_line(&buf_kill, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            full_kill.contains("Confirm Kill Session"),
            "full={full_kill}"
        );
        assert!(full_kill.contains("y kill"), "full={full_kill}");
    }

    #[test]
    fn renders_tabline_status_badges_filter_pill_and_buffer_picker_filter_header() {
        use vix_core::{BufferKind, TablineFilter, TerminalSession};

        let config = Config::default();
        let mut state = AppState::new(
            VixBuffer::from_text("hello", Some(PathBuf::from("main.rs"))),
            &config,
        );
        state.tabline = true;
        state.icon_style = "ascii".to_string();
        let file_doc = state.active_doc;

        let mut s_blocked = TerminalSession::new_headless(80, 24, "claude", BufferKind::Agent);
        s_blocked.feed_bytes(b"\x1b]7501;state=blocked:kind=permission\x07");
        s_blocked.meta.title = Some("claude".to_string());
        state.attach_terminal_session_in_new_tab(s_blocked);

        let mut s_work = TerminalSession::new_headless(80, 24, "agy", BufferKind::Agent);
        s_work.feed_bytes(b"\x1b]7501;state=working\x07");
        s_work.meta.title = Some("agy".to_string());
        state.attach_terminal_session_in_new_tab(s_work);

        let mut s_term = TerminalSession::new_headless(80, 24, "/bin/sh", BufferKind::Terminal);
        s_term.meta.title = Some("zsh".to_string());
        state.attach_terminal_session_in_new_tab(s_term);

        let _ = file_doc;
        state.dispatch(Command::SelectTabByIndex(1));

        // All tabs visible with status badges
        let theme = Theme::default();
        let (buf_all, _) = render_to_buffer_and_cursor(&mut state, 100, 12);
        let tab_row = get_line(&buf_all, 0);
        assert!(tab_row.contains("main.rs"), "tab_row={tab_row:?}");
        assert!(tab_row.contains("! claude"), "tab_row={tab_row:?}");
        assert!(tab_row.contains("◐ agy"), "tab_row={tab_row:?}");
        assert!(tab_row.contains(">_ zsh"), "tab_row={tab_row:?}");
        let bang_x = (0..100u16)
            .find(|&x| {
                buf_all.cell((x, 0)).unwrap().symbol() == "!"
                    && x + 2 < 100
                    && buf_all.cell((x + 2, 0)).unwrap().symbol() == "c"
            })
            .expect("expected `!` badge before `claude` in tabline");
        assert_eq!(
            buf_all.cell((bang_x, 0)).unwrap().fg,
            theme.command_accent,
            "AgentState::Blocked tabline badge must use warm command_accent"
        );

        // Filtered tabline (:tabs agents)
        state.dispatch(Command::SetTablineFilter(TablineFilter::Agents));
        let (buf_agents, _) = render_to_buffer_and_cursor(&mut state, 100, 12);
        let tab_agents = get_line(&buf_agents, 0);
        assert!(tab_agents.contains("[agents]"), "tab_agents={tab_agents:?}");
        assert!(tab_agents.contains("claude"), "tab_agents={tab_agents:?}");
        assert!(!tab_agents.contains("main.rs"), "tab_agents={tab_agents:?}");
        assert!(!tab_agents.contains("zsh"), "tab_agents={tab_agents:?}");

        // Buffer picker filter header (All -> Files -> Agents -> Terms)
        state.dispatch(Command::OpenPicker(vix_core::PickerKind::Buffers));
        for expected in [
            "Buffers [All · Tab:filter]",
            "Buffers [Files · Tab:filter]",
            "Buffers [Agents · Tab:filter]",
            "Buffers [Terms · Tab:filter]",
        ] {
            let (pbuf, _) = render_to_buffer_and_cursor(&mut state, 90, 20);
            let full: String = (0..20)
                .map(|y| get_line(&pbuf, y))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                full.contains(expected),
                "expected {expected:?} in picker render:\n{full}"
            );
            state.dispatch(Command::PickerCycleFilter);
        }
    }

    #[test]
    fn renders_floating_attention_toast_without_obscuring_command_bar() {
        use vix_core::{AttentionKind, AttentionToast, DocId};

        let config = Config::default();
        let mut state = AppState::new(VixBuffer::from_text("hello", None), &config);
        state.set_message(MessageKind::Info, "cmd-bar-visible");
        state.attention_toast = Some(AttentionToast {
            doc_id: DocId(2),
            title: "claude".to_string(),
            message: "Permission needed".to_string(),
            kind: AttentionKind::Permission,
        });

        let (buf, _) = render_to_buffer_and_cursor(&mut state, 90, 16);
        let full: String = (0..16)
            .map(|y| get_line(&buf, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            full.contains("▎ claude")
                && full.contains("spc a")
                && full.contains("▎ Permission needed"),
            "expected 2-row borderless toast content, got:\n{full}"
        );
        // Command bar at last row (y = 15) must remain unobstructed
        let cmd_row = get_line(&buf, 15);
        assert!(cmd_row.contains("cmd-bar-visible"), "cmd_row={cmd_row:?}");

        // Tiny terminal safety (toast skipped cleanly, no panic)
        let _ = render_to_buffer_and_cursor(&mut state, 12, 4);
    }

    #[test]
    fn renders_combining_characters_in_live_terminal_snapshot() {
        use vix_core::{BufferKind, TerminalSession};

        let config = Config::default();
        let mut state = AppState::new(VixBuffer::empty(), &config);
        let mut session = TerminalSession::new_headless(20, 4, "/bin/sh", BufferKind::Terminal);
        session.feed_bytes("e\u{0301}x".as_bytes());
        state.attach_terminal_session(session, None);

        let (buf, _) = render_to_buffer_and_cursor(&mut state, 24, 8);
        assert_eq!(buf.cell((0, 1)).unwrap().symbol(), "e\u{0301}");
        assert_eq!(buf.cell((1, 1)).unwrap().symbol(), "x");

        // Complete symbol width (e.g. `#\u{FE0F}` = width 2) in last inner column must clip to " "
        let mut s2 = TerminalSession::new_headless(4, 2, "/bin/sh", BufferKind::Terminal);
        s2.feed_bytes("abc#\u{FE0F}".as_bytes());
        state.attach_terminal_session(s2, None);
        // Width 4 -> borderless inner width 4 (cols 0..=3)
        let (buf2, _) = render_to_buffer_and_cursor(&mut state, 4, 6);
        assert_eq!(buf2.cell((0, 1)).unwrap().symbol(), "a");
        assert_eq!(buf2.cell((3, 1)).unwrap().symbol(), " ");
    }

    #[test]
    fn renders_selected_session_title_in_one_row_agents_sidebar() {
        use vix_core::{BufferKind, TerminalSession};

        let config = Config::default();
        let mut state = AppState::new(VixBuffer::from_text("code", None), &config);
        let file_doc = state.active_doc;

        let mut s_agent = TerminalSession::new_headless(80, 24, "claude", BufferKind::Agent);
        s_agent.feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=Preview details\x07");
        s_agent.meta.title = Some("claude-one".to_string());
        state.attach_terminal_session(s_agent, None);

        state.dispatch(Command::SwitchBuffer(file_doc.0));
        state.dispatch(Command::ToggleAgentsPanel);
        assert_eq!(state.mode, Mode::AgentsSidebar);

        // Total height 5 (tabline on row 0) => sidebar height 2 => tabs_row at y=1, 1-row body at y=2!
        let (buf, _) = render_to_buffer_and_cursor(&mut state, 80, 5);
        let inner_row = get_line(&buf, 2);
        assert!(
            inner_row.contains("claude-one"),
            "expected selected session title in 1-row sidebar, got: {inner_row:?}"
        );
        assert!(
            !inner_row.contains("Preview details"),
            "1-row sidebar should anchor on title row, not preview row: {inner_row:?}"
        );
    }

    #[test]
    fn agents_popups_scroll_horizontally_with_cursor_and_handle_unicode_and_tiny_terminals() {
        use vix_core::{BufferKind, TerminalSession};

        let config = Config::default();
        let mut state = AppState::new(VixBuffer::from_text("code", None), &config);
        let file_doc = state.active_doc;
        let session = TerminalSession::new_headless(40, 6, "claude", BufferKind::Agent);
        state.attach_terminal_session(session, None);
        state.dispatch(Command::SwitchBuffer(file_doc.0));
        state.dispatch(Command::ToggleAgentsPanel);
        assert_eq!(state.mode, Mode::AgentsSidebar);

        // NewAgent popup with long command exceeding popup inner width (50 cols at width=80)
        state.dispatch(Command::AgentsPromptNewAgent);
        let long_cmd = "claude --resume 12345678-90ab-cdef-1234-567890abcdef --model sonnet-tail";
        for c in long_cmd.chars() {
            state.dispatch(Command::AgentsPromptPushChar(c));
        }
        let (buf_end, cursor_end) = render_to_buffer_and_cursor(&mut state, 80, 14);
        let popup_x = (80u16 - 52) / 2;
        let popup_y = (14u16 - 6) / 2;
        let input_y = popup_y + 2; // pad_y=1 -> header at popup_y+1, input at popup_y+2
        let input_row = get_line(&buf_end, input_y);
        assert!(
            input_row.contains("sonnet-tail"),
            "expected horizontally scrolled tail in NewAgent popup, got: {input_row:?}"
        );
        let (cx_end, cy_end) = cursor_end.expect("NewAgent popup must position cursor");
        assert_eq!(cy_end, input_y);
        assert!(
            cx_end > popup_x && cx_end < popup_x + 51,
            "cursor_end=({cx_end}, {cy_end})"
        );

        // Move cursor to Home -> viewport scrolls back to beginning of command
        state
            .agents_panel
            .prompt
            .as_mut()
            .unwrap()
            .prompt
            .move_home();
        let (buf_home, cursor_home) = render_to_buffer_and_cursor(&mut state, 80, 14);
        let home_row = get_line(&buf_home, input_y);
        assert!(
            home_row.contains("claude --resume"),
            "expected start of command after Home, got: {home_row:?}"
        );
        assert_eq!(cursor_home.unwrap().0, popup_x + 2 + 4); // pad_x=2 + "  > " (4)

        // Rename popup with wide CJK, combining diacritics, and ZWJ emoji
        state.dispatch(Command::AgentsPromptCancel);
        state.dispatch(Command::AgentsPromptRename);
        let prompt_state = &mut state.agents_panel.prompt.as_mut().unwrap().prompt;
        prompt_state.open("前缀_e\u{0301}_👨‍👩‍👧‍👦_1234567890_SUFFIX");
        let (buf_ren, cursor_ren) = render_to_buffer_and_cursor(&mut state, 30, 12);
        let ren_popup_y = (12u16 - 6) / 2;
        let ren_row = get_line(&buf_ren, ren_popup_y + 2);
        assert!(
            ren_row.contains("SUFFIX"),
            "expected scrolled tail in narrow Unicode Rename popup, got: {ren_row:?}"
        );
        let (cx_ren, _) = cursor_ren.expect("Rename popup must position cursor");
        assert!(cx_ren < 30);

        // Tiny / zero terminal dimensions must never panic
        for &(w, h) in &[(0, 0), (1, 1), (4, 2), (10, 5), (14, 5)] {
            let _ = render_to_buffer_and_cursor(&mut state, w, h);
        }
    }

    #[test]
    fn agents_popup_renders_above_active_attention_toast() {
        use vix_core::{AttentionKind, AttentionToast, DocId};

        let config = Config::default();
        let mut state = AppState::new(VixBuffer::from_text("code", None), &config);
        state.dispatch(Command::ToggleAgentsPanel);
        state.dispatch(Command::AgentsPromptNewAgent);
        for c in "claude-task".chars() {
            state.dispatch(Command::AgentsPromptPushChar(c));
        }
        state.attention_toast = Some(AttentionToast {
            doc_id: DocId(9),
            title: "agent-alert".to_string(),
            message: "TOAST_SHOULD_STAY_UNDERNEATH".to_string(),
            kind: AttentionKind::Permission,
        });

        // Compact 60x8 area: toast sits at y=2..4 on right; popup (h=6) sits centered at x=4..56, y=1..7.
        // With pad_y=1, header is at popup_y+1 (y=2) and input is at popup_y+2 (y=3), directly overlapping toast!
        let (buf, _) = render_to_buffer_and_cursor(&mut state, 60, 8);
        let popup_x = (60u16 - 52) / 2;
        let popup_y = (8u16 - 6) / 2;
        let popup_title_slice: String = (popup_x..popup_x + 52)
            .map(|x| buf.cell((x, popup_y + 1)).unwrap().symbol())
            .collect();
        let popup_input_slice: String = (popup_x..popup_x + 52)
            .map(|x| buf.cell((x, popup_y + 2)).unwrap().symbol())
            .collect();
        assert!(
            popup_title_slice.contains("New Agent Session"),
            "popup title was obscured by toast: {popup_title_slice:?}"
        );
        assert!(
            popup_input_slice.contains("claude-task"),
            "popup input was obscured by toast: {popup_input_slice:?}"
        );
        assert!(
            !popup_input_slice.contains("TOAST_SHOULD_STAY_UNDERNEATH"),
            "toast bled over active popup input row: {popup_input_slice:?}"
        );
    }

    fn make_test_global_search_state(
        hits: Vec<vix_core::GlobalSearchHit>,
        preview: Option<vix_core::SearchPreview>,
    ) -> AppState {
        let config = Config::default();
        let mut state = AppState::new(VixBuffer::from_text("fn main() {}\n", None), &config);
        state.open_global_search_in(PathBuf::from("."), None);
        let gs = state.global_search.as_mut().unwrap();
        gs.prompt.open("needle");
        gs.hits = hits;
        gs.preview = preview;
        state
    }

    fn sample_global_search_hits() -> Vec<vix_core::GlobalSearchHit> {
        use vix_core::{BufferKind, DocId, GlobalSearchHit, SearchTarget};
        vec![
            GlobalSearchHit {
                target: SearchTarget::DiskFile {
                    path: PathBuf::from("src/main.rs"),
                    rel_path: "src/main.rs".to_string(),
                    line_byte_offset: 0,
                },
                line: 41,
                match_byte_range: (8, 14),
                line_text: "    let needle = 42;".to_string(),
                snippet_byte_offset: 0,
                matched_text: "needle".to_string(),
            },
            GlobalSearchHit {
                target: SearchTarget::OpenBuffer {
                    doc_id: DocId(2),
                    display_name: "notes.md".to_string(),
                    path: Some(PathBuf::from("notes.md")),
                    is_dirty: true,
                },
                line: 2,
                match_byte_range: (4, 10),
                line_text: "See needle here".to_string(),
                snippet_byte_offset: 0,
                matched_text: "needle".to_string(),
            },
            GlobalSearchHit {
                target: SearchTarget::OpenBuffer {
                    doc_id: DocId(3),
                    display_name: "clean.rs".to_string(),
                    path: Some(PathBuf::from("clean.rs")),
                    is_dirty: false,
                },
                line: 0,
                match_byte_range: (0, 6),
                line_text: "needle()".to_string(),
                snippet_byte_offset: 0,
                matched_text: "needle".to_string(),
            },
            GlobalSearchHit {
                target: SearchTarget::Terminal {
                    doc_id: DocId(4),
                    kind: BufferKind::Agent,
                    title: "claude-1".to_string(),
                    abs_phys_row: 10,
                    phys_col: 0,
                    history_at_capture: 20,
                    evicted_at_capture: 0,
                    in_alt_screen: false,
                },
                line: 9,
                match_byte_range: (6, 12),
                line_text: "Found needle in logs".to_string(),
                snippet_byte_offset: 0,
                matched_text: "needle".to_string(),
            },
            GlobalSearchHit {
                target: SearchTarget::Terminal {
                    doc_id: DocId(5),
                    kind: BufferKind::Terminal,
                    title: "zsh".to_string(),
                    abs_phys_row: 4,
                    phys_col: 0,
                    history_at_capture: 5,
                    evicted_at_capture: 0,
                    in_alt_screen: false,
                },
                line: 3,
                match_byte_range: (5, 11),
                line_text: "echo needle".to_string(),
                snippet_byte_offset: 0,
                matched_text: "needle".to_string(),
            },
        ]
    }

    fn sample_global_search_preview() -> vix_core::SearchPreview {
        use vix_core::{PreviewLine, SearchPreview};
        SearchPreview {
            title: "src/main.rs".to_string(),
            lines: vec![
                PreviewLine {
                    line_num: 41,
                    text: "fn compute() {".to_string(),
                    is_match: false,
                    match_byte_range: None,
                },
                PreviewLine {
                    line_num: 42,
                    text: "    let needle = 42;".to_string(),
                    is_match: true,
                    match_byte_range: Some((8, 14)),
                },
                PreviewLine {
                    line_num: 43,
                    text: "    needle + 1".to_string(),
                    is_match: false,
                    match_byte_range: None,
                },
            ],
        }
    }

    #[test]
    fn renders_global_search_modal_wide_layout_badges_highlights_preview_and_cursor() {
        let theme = Theme::default();
        let mut state = make_test_global_search_state(
            sample_global_search_hits(),
            Some(sample_global_search_preview()),
        );
        state.global_search.as_mut().unwrap().filter = vix_core::GlobalSearchFilter::Agents;

        let (buf, cursor) = render_to_buffer_and_cursor(&mut state, 120, 35);
        let full: String = (0..35)
            .map(|y| get_line(&buf, y))
            .collect::<Vec<_>>()
            .join("\n");

        // Status bar shows " SEARCH " mode pill
        let status_row = get_line(&buf, 33);
        assert!(
            status_row.contains(" SEARCH "),
            "expected SEARCH mode pill in status bar, got: {status_row:?}"
        );

        // Modal geometry at 120x35: modal_w=108 (x=6..114), modal_h=28 (y=3..31), pad_x=2, pad_y=1
        let modal_x = (120u16 - 108) / 2;
        let modal_y = (35u16 - 28) / 2;
        let header_y = modal_y + 1;
        let top_border = get_line(&buf, header_y);
        assert!(
            top_border.contains("All · Files · Buffers · Agents · Terms"),
            "expected source filter pills in modal header: {top_border:?}"
        );
        assert!(
            top_border.contains("(5 hits · Smart · Literal)") && top_border.contains("esc"),
            "expected live count/status badge and esc in modal header: {top_border:?}"
        );

        // Active filter pill ("Agents") highlighted in command_accent
        let agents_col = top_border.find("Agents").expect("Agents pill present");
        let agents_x = unicode_width::UnicodeWidthStr::width(&top_border[..agents_col]) as u16;
        assert_eq!(
            buf.cell((agents_x, header_y)).unwrap().fg,
            theme.command_accent,
            "active filter pill must use theme.command_accent"
        );

        // Two-tone footer hint bar at modal_y + modal_h - 2
        let bottom_border = get_line(&buf, modal_y + 26);
        assert!(
            bottom_border.contains("↵ open")
                && bottom_border.contains("tab filter")
                && bottom_border.contains("ctrl+t case")
                && bottom_border.contains("ctrl+r regex")
                && bottom_border.contains("alt+h hidden")
                && bottom_border.contains("esc nav"),
            "expected two-tone footer hint bar: {bottom_border:?}"
        );

        // Prompt bar on bg_surface0, [EDIT] badge, & cursor position inside prompt
        let prompt_y = modal_y + 2;
        let prompt_row = get_line(&buf, prompt_y);
        assert!(
            prompt_row.contains("> needle") && prompt_row.contains("[EDIT]"),
            "prompt_row={prompt_row:?}"
        );
        let (cx, cy) = cursor.expect("global search must place cursor in prompt");
        assert_eq!(cy, prompt_y);
        assert_eq!(cx, modal_x + 2 + 4 + 6); // inner.x (modal_x + 2) + "  > " (4) + "needle" (6)

        // All 5 source badges present with distinct theme colors.
        // Hit #0 ([FILE]) is selected (uses fg_primary over selection_bg);
        // unselected [FILE] rows use muted fg_muted.
        for (badge, expected_fg) in [
            ("[FILE]", theme.fg_primary),
            ("[BUF+]", theme.command_accent),
            ("[BUF]", theme.normal_accent),
            ("[AGNT]", theme.agents_accent),
            ("[TERM]", theme.terminal_accent),
        ] {
            assert!(
                full.contains(badge),
                "expected badge {badge} in render:\n{full}"
            );
            let mut found_colored = false;
            for y in (modal_y + 4)..(modal_y + 12) {
                let row = get_line(&buf, y);
                if let Some(byte_pos) = row.find(badge) {
                    let col = unicode_width::UnicodeWidthStr::width(&row[..byte_pos]) as u16;
                    if buf.cell((col, y)).unwrap().fg == expected_fg {
                        found_colored = true;
                        break;
                    }
                }
            }
            assert!(
                found_colored,
                "badge {badge} did not have expected fg {expected_fg:?}"
            );
        }

        // First hit (selected): non-match snippet text uses fg_primary over selection_bg,
        // while "needle" uses search_current_bg / search_current_fg
        let first_hit_y = modal_y + 4;
        let first_hit_row = get_line(&buf, first_hit_y);
        assert!(first_hit_row.contains("▎ [FILE] src/main.rs:42"));
        let let_byte = first_hit_row.find("let ").expect("let in hit snippet");
        let let_x = unicode_width::UnicodeWidthStr::width(&first_hit_row[..let_byte]) as u16;
        let let_cell = buf.cell((let_x, first_hit_y)).unwrap();
        assert_eq!(let_cell.bg, theme.selection_bg);
        assert_eq!(
            let_cell.fg, theme.fg_primary,
            "selected hit snippet non-match text must use high-contrast fg_primary on selection_bg"
        );
        let left_needle_byte = first_hit_row.find("needle").expect("needle in hit snippet");
        let left_needle_x =
            unicode_width::UnicodeWidthStr::width(&first_hit_row[..left_needle_byte]) as u16;
        let hit_cell = buf.cell((left_needle_x, first_hit_y)).unwrap();
        assert_eq!(hit_cell.bg, theme.search_current_bg);
        assert_eq!(hit_cell.fg, theme.search_current_fg);

        // Moving selection off hit #0 restores muted fg_muted on unselected [FILE] badge
        state.global_search.as_mut().unwrap().selected = 1;
        let (buf_unsel, _) = render_to_buffer_and_cursor(&mut state, 120, 35);
        let unsel_file_row = get_line(&buf_unsel, first_hit_y);
        let file_badge_byte = unsel_file_row.find("[FILE]").expect("[FILE] badge");
        let file_badge_x =
            unicode_width::UnicodeWidthStr::width(&unsel_file_row[..file_badge_byte]) as u16;
        assert_eq!(
            buf_unsel.cell((file_badge_x, first_hit_y)).unwrap().fg,
            theme.fg_muted,
            "unselected [FILE] badge should use muted fg_muted"
        );
        state.global_search.as_mut().unwrap().selected = 0;

        // Side-by-side preview pane (right side): title, ▸ match line (fg_primary line num over
        // selection_bg), muted fg_muted on context line numbers, and match highlight
        assert!(
            full.contains("▸42"),
            "expected preview ▸42 match indicator:\n{full}"
        );
        let mut found_preview_match_hl = false;
        for y in (modal_y + 4)..(modal_y + 20) {
            let row = get_line(&buf, y);
            if let Some(ind_byte) = row.find("▸42") {
                let ind_x = unicode_width::UnicodeWidthStr::width(&row[..ind_byte]) as u16;
                assert_eq!(
                    buf.cell((ind_x + 1, y)).unwrap().fg,
                    theme.fg_primary,
                    "preview match line number over selection_bg should use fg_primary for contrast"
                );
                assert_eq!(buf.cell((ind_x + 1, y)).unwrap().bg, theme.selection_bg);
                assert_eq!(
                    buf.cell((ind_x + 1, y - 1)).unwrap().fg,
                    theme.fg_muted,
                    "non-match context preview line number should use muted fg_muted"
                );
                let after = &row[ind_byte..];
                let rel_needle = after.find("needle").expect("needle in preview match line");
                let needle_x =
                    ind_x + unicode_width::UnicodeWidthStr::width(&after[..rel_needle]) as u16;
                let pcell = buf.cell((needle_x, y)).unwrap();
                assert_eq!(pcell.bg, theme.search_current_bg);
                assert_eq!(pcell.fg, theme.search_current_fg);
                found_preview_match_hl = true;
                break;
            }
        }
        assert!(found_preview_match_hl, "expected highlighted preview match");
    }

    #[test]
    fn renders_global_search_narrow_collapses_preview_and_tiny_terminals_never_panic() {
        let mut state = make_test_global_search_state(
            sample_global_search_hits(),
            Some(sample_global_search_preview()),
        );

        // 60x20 -> modal_w=54, inner.width=52 (< 72) -> collapses cleanly to hit-list-only!
        let (buf, cursor) = render_to_buffer_and_cursor(&mut state, 60, 20);
        let full: String = (0..20)
            .map(|y| get_line(&buf, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            full.contains("[FILE]") && full.contains("[BUF+]"),
            "narrow modal should still render hit list:\n{full}"
        );
        assert!(
            !full.contains("▸42") && !full.contains("fn compute()"),
            "narrow modal (<72 inner cols) must collapse preview pane:\n{full}"
        );
        let (cx, cy) = cursor.expect("narrow modal still positions prompt cursor");
        assert!(cx < 60 && cy < 20);

        // Tiny & degenerate terminals must NEVER panic
        for &(w, h) in &[(0, 0), (1, 1), (8, 2), (10, 2), (12, 5), (15, 6), (40, 10)] {
            let _ = render_to_buffer_and_cursor(&mut state, w, h);
        }
    }

    #[test]
    fn renders_global_search_unicode_cjk_zwj_combining_prompt_scroll_and_snippets() {
        use vix_core::{GlobalSearchHit, PreviewLine, SearchPreview, SearchTarget};

        let hit_text = "前_e\u{0301}_👨‍👩‍👧‍👦_日本語_MATCH_中文字_tail";
        let match_start = hit_text.find("MATCH").unwrap();
        let match_end = match_start + "MATCH".len();

        let hits = vec![
            GlobalSearchHit {
                target: SearchTarget::DiskFile {
                    path: PathBuf::from("目录/café_👨‍👩‍👧‍👦.rs"),
                    rel_path: "目录/cafe\u{0301}_👨‍👩‍👧‍👦.rs".to_string(),
                    line_byte_offset: 0,
                },
                line: 7,
                match_byte_range: (match_start, match_end),
                line_text: hit_text.to_string(),
                snippet_byte_offset: 0,
                matched_text: "MATCH".to_string(),
            },
            // Intentionally non-char-boundary byte range inside multi-byte CJK/ZWJ must never panic!
            GlobalSearchHit {
                target: SearchTarget::DiskFile {
                    path: PathBuf::from("wide.rs"),
                    rel_path: "wide.rs".to_string(),
                    line_byte_offset: 0,
                },
                line: 8,
                match_byte_range: (1, 7),
                line_text: "日本語👨‍👩‍👧‍👦e\u{0301}".to_string(),
                snippet_byte_offset: 0,
                matched_text: "本".to_string(),
            },
        ];
        let preview = SearchPreview {
            title: "目录/cafe\u{0301}_👨‍👩‍👧‍👦.rs".to_string(),
            lines: vec![PreviewLine {
                line_num: 8,
                text: format!("\t{hit_text}"),
                is_match: true,
                match_byte_range: Some((match_start + 1, match_end + 1)),
            }],
        };

        let mut state = make_test_global_search_state(hits, Some(preview));
        // Long Unicode query exceeding prompt width so horizontal_window scrolls with cursor
        let long_query =
            "前缀_e\u{0301}_👨‍👩‍👧‍👦_日本語検索_1234567890_abcdefghijklmnopqrstuvwxyz_TAIL_QUERY";
        state
            .global_search
            .as_mut()
            .unwrap()
            .prompt
            .open(long_query);

        // Render at narrow width (50x16) so prompt MUST scroll horizontally
        let (buf, cursor) = render_to_buffer_and_cursor(&mut state, 50, 16);
        let modal_w = (50usize * 9 / 10).clamp(40, 140).min(50) as u16;
        let modal_h = (16usize * 4 / 5).clamp(10, 34).min(16) as u16;
        let modal_x = (50 - modal_w) / 2;
        let modal_y = (16 - modal_h) / 2;
        let prompt_y = modal_y + 2; // pad_y=1 -> header at modal_y+1, prompt at modal_y+2
        let prompt_row = get_line(&buf, prompt_y);
        assert!(
            prompt_row.contains("TAIL_QUERY"),
            "expected horizontally scrolled tail in Unicode prompt, got: {prompt_row:?}"
        );
        let (cx, cy) = cursor.expect("cursor positioned");
        assert_eq!(cy, prompt_y);
        assert!(
            cx >= modal_x + 4 && cx < modal_x + modal_w - 2,
            "cursor must stay clamped inside input rect: cx={cx}, modal_x={modal_x}, modal_w={modal_w}"
        );

        // Render wide (110x28) so both Unicode hit list and Unicode preview render cleanly
        let (buf_wide, _) = render_to_buffer_and_cursor(&mut state, 110, 28);
        let wide_full: String = (0..28)
            .map(|y| get_line(&buf_wide, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(wide_full.contains("MATCH"), "wide_full=\n{wide_full}");
        // Ratatui stores double-width CJK chars across two cells (char + spacer)
        assert!(
            wide_full.contains("日 本 語")
                && wide_full.contains("e\u{0301}")
                && wide_full.contains("👨‍👩‍👧‍👦"),
            "expected CJK, combining mark, and ZWJ emoji intact in wide render:\n{wide_full}"
        );
    }

    #[test]
    fn renders_global_search_states_empty_error_truncated_scanning_scroll_and_toast_zorder() {
        use vix_core::{AttentionKind, AttentionToast, DocId, GlobalSearchHit, SearchTarget};

        let theme = Theme::default();

        // 1. Empty query friendly hint
        let mut state = make_test_global_search_state(Vec::new(), None);
        state.global_search.as_mut().unwrap().prompt.clear_input();
        let (buf_empty, _) = render_to_buffer_and_cursor(&mut state, 100, 24);
        let full_empty: String = (0..24)
            .map(|y| get_line(&buf_empty, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            full_empty.contains("Type to search files, open buffers, agents & terminals..."),
            "expected empty-query hint:\n{full_empty}"
        );

        // 2. Non-empty query with zero matches & not searching -> "No matches found"
        state
            .global_search
            .as_mut()
            .unwrap()
            .prompt
            .open("zzz_none");
        let (buf_none, _) = render_to_buffer_and_cursor(&mut state, 100, 24);
        let full_none: String = (0..24)
            .map(|y| get_line(&buf_none, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            full_none.contains("No matches found"),
            "expected 'No matches found':\n{full_none}"
        );

        // 3. Invalid regex error banner (multi-line error sanitized cleanly in theme.error_fg)
        {
            let gs = state.global_search.as_mut().unwrap();
            gs.regex_mode = true;
            gs.error = Some(
                "regex parse error:\n    [unclosed\nerror: unclosed character class".to_string(),
            );
        }
        let (buf_err, _) = render_to_buffer_and_cursor(&mut state, 100, 24);
        let modal_h = (24usize * 4 / 5).clamp(10, 34).min(24) as u16;
        let modal_y = (24 - modal_h) / 2;
        let err_y = modal_y + 4;
        let err_row = get_line(&buf_err, err_y);
        assert!(
            err_row.contains("regex parse error:") && err_row.contains("unclosed character class"),
            "expected sanitized single-line error banner, got: {err_row:?}"
        );
        let err_col = unicode_width::UnicodeWidthStr::width(
            &err_row[..err_row.find("regex parse error:").unwrap()],
        ) as u16;
        assert_eq!(buf_err.cell((err_col, err_y)).unwrap().fg, theme.error_fg);

        // 4. Truncated (1000+) + Regex + Hidden + [scanning…] + deep scroll + painted ABOVE attention toast
        let many_hits: Vec<GlobalSearchHit> = (0..1000)
            .map(|i| GlobalSearchHit {
                target: SearchTarget::DiskFile {
                    path: PathBuf::from(format!("src/file_{i}.rs")),
                    rel_path: format!("src/file_{i}.rs"),
                    line_byte_offset: 0,
                },
                line: i,
                match_byte_range: (0, 6),
                line_text: format!("target_{i}"),
                snippet_byte_offset: 0,
                matched_text: "target".to_string(),
            })
            .collect();
        {
            let gs = state.global_search.as_mut().unwrap();
            gs.error = None;
            gs.hits = many_hits;
            gs.selected = 750;
            gs.truncated = true;
            gs.regex_mode = true;
            gs.include_hidden = true;
            gs.searching = true;
        }
        state.attention_toast = Some(AttentionToast {
            doc_id: DocId(9),
            title: "agent-alert".to_string(),
            message: "TOAST_MUST_STAY_UNDER_SEARCH_MODAL".to_string(),
            kind: AttentionKind::Permission,
        });

        let (buf_busy, _) = render_to_buffer_and_cursor(&mut state, 120, 24);
        let busy_modal_y = (24 - (24usize * 4 / 5).clamp(10, 34).min(24) as u16) / 2;
        let top_row = get_line(&buf_busy, busy_modal_y + 1);
        assert!(
            top_row.contains("1000+ hits · truncated")
                && top_row.contains("Regex")
                && top_row.contains("Hidden")
                && top_row.contains("[scanning…]"),
            "expected truncated + regex + hidden + scanning badges in top row: {top_row:?}"
        );
        let full_busy: String = (0..24)
            .map(|y| get_line(&buf_busy, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            full_busy.contains("▎ [FILE] src/file_750.rs:751"),
            "expected scrolled selected hit #750 visible:\n{full_busy}"
        );
        assert!(
            !full_busy.contains("TOAST_MUST_STAY_UNDER_SEARCH_MODAL"),
            "GlobalSearch modal must paint cleanly above active attention toast:\n{full_busy}"
        );
    }

    #[test]
    fn renders_global_search_modal_cleanly_across_all_five_themes() {
        let mut state = make_test_global_search_state(
            sample_global_search_hits(),
            Some(sample_global_search_preview()),
        );

        for name in vix_core::config::VALID_THEMES {
            let theme = Theme::by_name(name).expect("valid theme");
            let backend = TestBackend::new(100, 26);
            let mut terminal = Terminal::new(backend).unwrap();
            crate::terminal::sync_viewport(&mut state, Rect::new(0, 0, 100, 26));
            terminal.draw(|f| render(f, &state, &theme)).unwrap();
            let buf = terminal.backend().buffer();

            // Status bar mode label uses theme.command_accent fg and dimmed bg_crust backdrop under modal
            let status_row = get_line(buf, 24);
            assert!(
                status_row.contains(" SEARCH "),
                "theme {name}: expected SEARCH mode label, got {status_row:?}"
            );
            assert_eq!(buf.cell((2, 24)).unwrap().fg, theme.command_accent);
            assert_eq!(buf.cell((2, 24)).unwrap().bg, theme.bg_crust);
            assert!(buf.cell((2, 24)).unwrap().modifier.contains(Modifier::DIM));

            // Borderless modal surface uses theme.bg_elevated without wireframe borders or dimming
            let modal_w = (100usize * 9 / 10).clamp(40, 140).min(100) as u16;
            let modal_h = (26usize * 4 / 5).clamp(10, 34).min(26) as u16;
            let modal_x = (100 - modal_w) / 2;
            let modal_y = (26 - modal_h) / 2;
            assert_eq!(
                buf.cell((modal_x, modal_y)).unwrap().bg,
                theme.bg_elevated,
                "theme {name}: expected borderless modal surface in bg_elevated"
            );
            assert!(
                !buf.cell((modal_x, modal_y))
                    .unwrap()
                    .modifier
                    .contains(Modifier::DIM)
            );
        }
    }

    #[test]
    fn truncate_to_width_preserves_zwj_and_combining_clusters_at_all_widths() {
        let label = "目录/cafe\u{0301}_👨‍👩‍👧‍👦.rs:8";
        // Exact display width: 2+2+1+4+1+2+5 = 17 (ZWJ family emoji measures width 2, not 8)
        assert_eq!(truncate_to_width(label, 17), label);

        for max_w in 0..=20 {
            let truncated = truncate_to_width(label, max_w);
            let w = unicode_width::UnicodeWidthStr::width(truncated.as_str());
            assert!(
                w <= max_w,
                "max_w={max_w}: truncated={truncated:?} has width {w}"
            );
            assert!(
                !truncated.ends_with("\u{200d}…") && !truncated.ends_with('\u{200d}'),
                "max_w={max_w}: broken trailing ZWJ in {truncated:?}"
            );
            if truncated.contains('👨') {
                assert!(
                    truncated.contains("👨‍👩‍👧‍👦"),
                    "max_w={max_w}: split ZWJ family cluster in {truncated:?}"
                );
            }
            if truncated.contains("caf") && truncated.ends_with("e…") {
                panic!("max_w={max_w}: split combining accent from 'e' in {truncated:?}");
            }
        }
    }

    #[test]
    fn display_cluster_and_sanitization_helpers_strip_control_chars_and_tabs() {
        // Control char followed by combining mark stays standalone so control is stripped cleanly
        let c1 = iter_display_clusters("\x1b\u{0301}");
        assert_eq!(c1.len(), 2);
        assert_eq!(c1[0].3, "\x1b");
        assert_eq!(c1[0].2, 0);
        assert_eq!(c1[1].3, "\u{0301}");

        // ZWJ followed by control char must not swallow the control char
        let c2 = iter_display_clusters("a\u{200d}\x1b");
        assert_eq!(c2.len(), 2);
        assert_eq!(c2[0].3, "a\u{200d}");
        assert_eq!(c2[1].3, "\x1b");
        assert_eq!(c2[1].2, 0);

        // sanitize_single_line replaces tabs with space and strips C0/C1 control chars
        let clean = sanitize_single_line("\x1b[31merr\tmsg\x07\n  line2\u{009b}ok");
        assert_eq!(clean, "[31merr msg line2ok");
        assert!(!clean.chars().any(char::is_control));

        // truncate_spans_to_width sanitizes tabs and raw control chars even when total_w <= max_w
        let short_spans = vec![Span::raw("a\tb\x1bc"), Span::raw("\u{0007}d\u{009b}e")];
        let sanitized = truncate_spans_to_width(short_spans, 40);
        let joined: String = sanitized.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(joined, "a bcde");
        assert!(!joined.chars().any(char::is_control));

        // truncate_to_width also sanitizes tabs and control chars on non-truncated strings
        assert_eq!(truncate_to_width("foo\t\x1bbar", 20), "foo bar");
    }

    #[test]
    fn push_highlighted_truncated_spans_windows_long_lines_around_match() {
        let normal = Style::default();
        let hl = Style::default()
            .bg(ratatui::style::Color::Yellow)
            .fg(ratatui::style::Color::Black);

        // 1. 80 leading ASCII chars before "NEEDLE" + trailing text, rendered into max_w = 36
        let prefix = "x".repeat(80);
        let suffix = "_trailing_context_0123456789";
        let line = format!("{prefix}NEEDLE{suffix}");
        let m_start = 80;
        let m_end = m_start + "NEEDLE".len();

        let mut spans = Vec::new();
        push_highlighted_truncated_spans(&mut spans, &line, Some((m_start, m_end)), 36, normal, hl);
        let joined: String = spans.iter().map(|s| s.content.as_ref()).collect();
        let display_w = unicode_width::UnicodeWidthStr::width(joined.as_str());
        assert!(
            display_w <= 36,
            "emitted width {display_w} exceeded max_w=36: {joined:?}"
        );
        assert!(
            joined.starts_with('…'),
            "expected leading ellipsis when skipping 80-char prefix: {joined:?}"
        );
        assert!(
            joined.ends_with('…'),
            "expected trailing ellipsis when suffix exceeds viewport: {joined:?}"
        );
        assert!(
            spans
                .iter()
                .any(|s| s.style == hl && s.content.as_ref() == "NEEDLE"),
            "expected highlighted NEEDLE span in {spans:?}"
        );

        // 2. Match at very end of a long line -> leading `…`, highlighted NEEDLE, no trailing `…`
        let end_line = format!("{}NEEDLE", "a".repeat(80));
        let mut end_spans = Vec::new();
        push_highlighted_truncated_spans(&mut end_spans, &end_line, Some((80, 86)), 36, normal, hl);
        let end_joined: String = end_spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(end_joined.starts_with('…') && end_joined.ends_with("NEEDLE"));
        assert_eq!(
            unicode_width::UnicodeWidthStr::width(end_joined.as_str()),
            36
        );
        assert!(
            end_spans
                .iter()
                .any(|s| s.style == hl && s.content.as_ref() == "NEEDLE")
        );

        // 3. Match already fits near start -> no leading `…`, trailing `…` present
        let early_line = format!("abc NEEDLE {}", "z".repeat(60));
        let mut early_spans = Vec::new();
        push_highlighted_truncated_spans(
            &mut early_spans,
            &early_line,
            Some((4, 10)),
            24,
            normal,
            hl,
        );
        let early_joined: String = early_spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(early_joined.starts_with("abc NEEDLE"));
        assert!(early_joined.ends_with('…'));

        // 4. Wide CJK + ZWJ + combining prefix across tiny and medium widths (0..=40)
        let uni_prefix = "日本語_e\u{0301}_👨‍👩‍👧‍👦_".repeat(6);
        let uni_line = format!("{uni_prefix}MATCH_中文字_tail_end");
        let uni_ms = uni_prefix.len();
        let uni_me = uni_ms + "MATCH".len();
        for max_w in 0..=40 {
            let mut u_spans = Vec::new();
            push_highlighted_truncated_spans(
                &mut u_spans,
                &uni_line,
                Some((uni_ms, uni_me)),
                max_w,
                normal,
                hl,
            );
            let u_joined: String = u_spans.iter().map(|s| s.content.as_ref()).collect();
            let uw = unicode_width::UnicodeWidthStr::width(u_joined.as_str());
            assert!(
                uw <= max_w,
                "max_w={max_w}: width {uw} exceeded budget in {u_joined:?}"
            );
            assert!(
                !u_joined.ends_with("\u{200d}…") && !u_joined.ends_with('\u{200d}'),
                "max_w={max_w}: dangling ZWJ in {u_joined:?}"
            );
            if max_w >= 8 {
                assert!(
                    u_spans
                        .iter()
                        .any(|s| s.style == hl && s.content.as_ref() == "MATCH"),
                    "max_w={max_w}: expected highlighted MATCH in {u_spans:?}"
                );
            }
        }

        // 5. End-to-end modal render: 80-char prefix before "NEEDLE" visible & highlighted in both
        //    hit-list snippet AND preview pane
        use vix_core::{GlobalSearchHit, PreviewLine, SearchPreview, SearchTarget};
        let long_hit_text = format!("{}NEEDLE_tail_value", "p".repeat(80));
        let hit = GlobalSearchHit {
            target: SearchTarget::DiskFile {
                path: PathBuf::from("src/long.rs"),
                rel_path: "src/long.rs".to_string(),
                line_byte_offset: 0,
            },
            line: 0,
            match_byte_range: (80, 86),
            line_text: long_hit_text.clone(),
            snippet_byte_offset: 0,
            matched_text: "NEEDLE".to_string(),
        };
        let preview = SearchPreview {
            title: "src/long.rs".to_string(),
            lines: vec![PreviewLine {
                line_num: 1,
                text: long_hit_text,
                is_match: true,
                match_byte_range: Some((80, 86)),
            }],
        };
        let mut state = make_test_global_search_state(vec![hit], Some(preview));
        let theme = Theme::default();
        let (buf, _) = render_to_buffer_and_cursor(&mut state, 120, 35);
        let modal_h = (35usize * 4 / 5).clamp(10, 34).min(35) as u16;
        let modal_y = (35 - modal_h) / 2;
        let hit_row = get_line(&buf, modal_y + 4);
        assert!(
            hit_row.contains("…") && hit_row.contains("NEEDLE"),
            "expected windowed hit snippet with leading … and NEEDLE, got: {hit_row:?}"
        );
        let preview_row = get_line(&buf, modal_y + 6);
        assert!(
            preview_row.contains("▸ 1")
                && preview_row.contains("…")
                && preview_row.contains("NEEDLE"),
            "expected windowed preview line with leading … and NEEDLE, got: {preview_row:?}"
        );
        let p_needle_col = unicode_width::UnicodeWidthStr::width(
            &preview_row[..preview_row.find("NEEDLE").unwrap()],
        ) as u16;
        assert_eq!(
            buf.cell((p_needle_col, modal_y + 6)).unwrap().bg,
            theme.search_current_bg
        );

        // 6. Tiny width max_w == 2 with a 2-col matching wide char at start_idx keeps "界" visible
        let mut wide2_spans = Vec::new();
        push_highlighted_truncated_spans(
            &mut wide2_spans,
            "界ab",
            Some((0, "界".len())),
            2,
            normal,
            hl,
        );
        assert_eq!(wide2_spans.len(), 1);
        assert_eq!(wide2_spans[0].content.as_ref(), "界");
        assert_eq!(wide2_spans[0].style, hl);
    }

    #[test]
    fn renders_global_search_debounce_searching_state_and_leading_whitespace_match() {
        use vix_core::{GlobalSearchHit, SearchTarget};

        let theme = Theme::default();

        // 1. During 45ms debounce (before worker starts), show "Searching…" + "[scanning…]"
        //    instead of flashing "No matches found"
        let mut state = make_test_global_search_state(Vec::new(), None);
        {
            let gs = state.global_search.as_mut().unwrap();
            gs.prompt.open("typing_query");
            gs.schedule_debounced();
            assert!(!gs.searching);
            assert!(gs.needs_poll());
        }
        let (buf_deb, _) = render_to_buffer_and_cursor(&mut state, 100, 24);
        let full_deb: String = (0..24)
            .map(|y| get_line(&buf_deb, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            full_deb.contains("[scanning…]") && full_deb.contains("Searching…"),
            "expected pending debounce to show [scanning…] and Searching…:\n{full_deb}"
        );
        assert!(
            !full_deb.contains("No matches found"),
            "debounce must not flash 'No matches found':\n{full_deb}"
        );

        // 2. Leading whitespace inside match_byte_range (e.g. regex `^ +`) is preserved & highlighted
        let indent_hit = GlobalSearchHit {
            target: SearchTarget::DiskFile {
                path: PathBuf::from("src/indent.rs"),
                rel_path: "src/indent.rs".to_string(),
                line_byte_offset: 0,
            },
            line: 0,
            match_byte_range: (0, 4),
            line_text: "    target".to_string(),
            snippet_byte_offset: 0,
            matched_text: "    ".to_string(),
        };
        let mut indent_state = make_test_global_search_state(vec![indent_hit], None);
        let (buf_ind, _) = render_to_buffer_and_cursor(&mut indent_state, 100, 24);
        let modal_h = (24usize * 4 / 5).clamp(10, 34).min(24) as u16;
        let modal_y = (24 - modal_h) / 2;
        let hit_y = modal_y + 4;
        let hit_row = get_line(&buf_ind, hit_y);
        assert!(
            hit_row.contains("src/indent.rs:1      target"),
            "expected 4-space matched indentation preserved after 2-space separator, got: {hit_row:?}"
        );
        let target_byte = hit_row.find("target").expect("target in snippet");
        let target_x = unicode_width::UnicodeWidthStr::width(&hit_row[..target_byte]) as u16;
        // All 4 spaces immediately before "target" must carry the match highlight
        for offset in 1..=4u16 {
            let cell = buf_ind.cell((target_x - offset, hit_y)).unwrap();
            assert_eq!(cell.symbol(), " ");
            assert_eq!(
                cell.bg, theme.search_current_bg,
                "matched indentation space -{offset} should be highlighted"
            );
        }
    }

    #[test]
    fn renders_global_search_nav_mode_hides_cursor_and_handles_tiny_terminals() {
        let theme = Theme::default();
        let mut state = make_test_global_search_state(
            sample_global_search_hits(),
            Some(sample_global_search_preview()),
        );
        state.global_search.as_mut().unwrap().nav_mode = true;

        let (buf, cursor) = render_to_buffer_and_cursor(&mut state, 120, 35);
        let modal_w = (120usize * 9 / 10).clamp(40, 140).min(120) as u16;
        let modal_h = (35usize * 4 / 5).clamp(10, 34).min(35) as u16;
        let modal_x = (120 - modal_w) / 2;
        let modal_y = (35 - modal_h) / 2;
        let prompt_y = modal_y + 2;

        // NAV sub-mode must not place the cursor in the prompt bar (cursor remains hidden at default (0, 0))
        assert_eq!(
            cursor,
            Some((0, 0)),
            "Global Search NAV sub-mode must hide the prompt text input cursor"
        );

        let prompt_row = get_line(&buf, prompt_y);
        assert!(
            prompt_row.contains("[NAV]"),
            "expected [NAV] badge in prompt row: {prompt_row:?}"
        );
        let nav_badge_col = prompt_row.find("[NAV]").expect("[NAV] badge");
        let nav_badge_x =
            unicode_width::UnicodeWidthStr::width(&prompt_row[..nav_badge_col]) as u16;
        assert_eq!(
            buf.cell((nav_badge_x, prompt_y)).unwrap().fg,
            theme.normal_accent,
            "NAV sub-mode badge should use theme.normal_accent"
        );
        assert_eq!(
            buf.cell((modal_x, modal_y)).unwrap().bg,
            theme.bg_elevated,
            "borderless modal surface should use theme.bg_elevated"
        );

        let bottom_border = get_line(&buf, modal_y + modal_h - 2);
        assert!(
            bottom_border.contains("j/k move")
                && bottom_border.contains("↵ open")
                && bottom_border.contains("v/s split")
                && bottom_border.contains("i edit")
                && bottom_border.contains("esc/q close"),
            "expected NAV two-tone footer hints, got: {bottom_border:?}"
        );

        // Zero panics on narrow/tiny terminals in both EDIT and NAV sub-modes
        for nav in [false, true] {
            state.global_search.as_mut().unwrap().nav_mode = nav;
            for (w, h) in [(0, 0), (1, 1), (4, 2), (10, 2), (12, 5), (20, 6), (40, 10)] {
                let _ = render_to_buffer_and_cursor(&mut state, w, h);
            }
        }
    }

    #[test]
    fn renders_terminal_inline_comments_live_badge_cursor_offset_popup_and_tiny_safety() {
        use vix_core::{
            BufferKind, KeyCode, KeyEvent, Modifiers, TerminalCommentAnchor, TerminalSession,
        };

        let non_git_dir =
            std::env::temp_dir().join(format!("vix-render-term-comments-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&non_git_dir);
        std::fs::create_dir_all(&non_git_dir).unwrap();

        let config = Config::default();
        let theme = Theme::default();
        let mut state = AppState::new(VixBuffer::empty(), &config);
        state.explorer.root = non_git_dir.clone();
        let mut session = TerminalSession::new_headless(78, 12, "claude", BufferKind::Agent);
        session.feed_bytes(b"ROW_ZERO\r\nROW_ONE\r\nROW_TWO\r\nROW_THREE\r\n");

        // Attach an open delivered comment on ROW_ZERO (long enough to soft-wrap at 40 cols)
        // and a detached comment so we verify both [N comments] and [N detached] badges!
        session.add_comment_anchor(TerminalCommentAnchor {
            comment_id: 1,
            monotonic_row: 0,
            end_monotonic_row: 0,
            detached: false,
            in_alt_screen: false,
            line_text: "ROW_ZERO".to_string(),
            body: "this is a soft wrapped review comment that should wrap onto a second line"
                .to_string(),
            resolved: false,
            delivered: true,
            author: "human".to_string(),
            store_path: None,
        });
        session.add_comment_anchor(TerminalCommentAnchor {
            comment_id: 2,
            monotonic_row: 0,
            end_monotonic_row: 0,
            detached: true,
            in_alt_screen: false,
            line_text: "EVICTED".to_string(),
            body: "detached note".to_string(),
            resolved: true,
            delivered: false,
            author: "human".to_string(),
            store_path: None,
        });

        state.attach_terminal_session(session, None);
        assert_eq!(state.mode, Mode::Terminal);

        // 1. Live Mode::Terminal: 1:1 grid untouched (no inline comment strip) + [2 comments] badge in status bar
        let (buf_live, _) = render_to_buffer_and_cursor(&mut state, 80, 16);
        let live_status = get_line(&buf_live, 14);
        assert!(
            live_status.contains("[2 comments]"),
            "expected [2 comments] badge in live terminal status, got: {live_status:?}"
        );
        // ROW_ZERO at y=1, ROW_ONE immediately below at y=2 (1:1 untouched!)
        assert!(get_line(&buf_live, 1).contains("ROW_ZERO"));
        assert!(get_line(&buf_live, 2).contains("ROW_ONE"));

        // 2. Vi Copy Mode: inline soft-wrapped comment strip + [sent] + [1 detached] badge + cursor offset!
        state.dispatch(Command::ExitTerminalMode);
        assert_eq!(state.mode, Mode::Normal);
        // Move Vi cursor to ROW_ONE (row 1)
        state.handle_key(KeyEvent::plain(KeyCode::Char('g')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('g')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('j')));
        assert_eq!(state.terminal.as_ref().unwrap().vi_cursor_abs_pos().0, 1);

        // Render at width 50 so the comment strip on ROW_ZERO soft-wraps across >= 2 rows!
        let (buf_copy, cursor_copy) = render_to_buffer_and_cursor(&mut state, 50, 16);
        let copy_status = get_line(&buf_copy, 14);
        assert!(
            copy_status.contains("[SCROLLBACK")
                || copy_status.contains("[2 comments]")
                || copy_status.contains("[1 detached]"),
            "expected status badges in copy mode status, got: {copy_status:?}"
        );
        assert!(get_line(&buf_copy, 1).contains("ROW_ZERO"));
        let strip_line1 = get_line(&buf_copy, 2);
        assert!(
            strip_line1.contains("#1") && strip_line1.contains("[sent]"),
            "expected comment #1 [sent] strip beneath ROW_ZERO, got: {strip_line1:?}"
        );
        assert_eq!(
            buf_copy.cell((2, 2)).unwrap().bg,
            theme.comment_open_bg,
            "comment strip should use theme.comment_open_bg"
        );
        // Find where ROW_ONE landed (pushed down by wrapped strip lines) and confirm Vi cursor lands on it!
        let row_one_y = (1..14u16)
            .find(|&y| get_line(&buf_copy, y).contains("ROW_ONE"))
            .expect("ROW_ONE must be rendered below wrapped comment strip");
        assert!(
            row_one_y >= 4,
            "expected soft-wrapped comment (>=2 rows) to push ROW_ONE to y>=4, got y={row_one_y}"
        );
        assert_eq!(
            cursor_copy,
            Some((0, row_one_y)),
            "Vi cursor must be offset by inline comment strips above it"
        );

        // Wide status check for [1 detached]
        let (buf_wide, _) = render_to_buffer_and_cursor(&mut state, 100, 16);
        let wide_status = get_line(&buf_wide, 14);
        assert!(
            wide_status.contains("[2 comments]") && wide_status.contains("[1 detached]"),
            "expected both [2 comments] and [1 detached] badges, got: {wide_status:?}"
        );

        // 3. Floating Add/Edit Terminal Comment popup + footer hints
        state.handle_key(KeyEvent::plain(KeyCode::Char('g')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('g')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('c')));
        assert!(state.term_comment_prompt.is_some());
        let (buf_popup, cursor_popup) = render_to_buffer_and_cursor(&mut state, 90, 20);
        let full_popup: String = (0..20)
            .map(|y| get_line(&buf_popup, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            full_popup.contains("Edit Terminal Comment #1"),
            "expected Edit Terminal Comment popup title:\n{full_popup}"
        );
        assert!(
            full_popup.contains("ctrl+s paste to PTY")
                && full_popup.contains("ctrl+r resolve")
                && full_popup.contains("ctrl+d del"),
            "expected Edit popup two-tone footer hints:\n{full_popup}"
        );
        assert!(
            cursor_popup.is_some(),
            "popup must position cursor inside input"
        );

        // 4. Tiny terminal & wide CJK/ZWJ emoji safety (must never panic!)
        state.handle_key(KeyEvent::new(KeyCode::Char('界'), Modifiers::NONE));
        for &(w, h) in &[(0, 0), (1, 1), (4, 3), (8, 3), (12, 5)] {
            let mut backend = TestBackend::new(w, h);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal
                .draw(|frame| render(frame, &state, &theme))
                .unwrap();
            backend = terminal.backend().clone();
            let _ = backend.buffer();
        }

        let _ = std::fs::remove_dir_all(&non_git_dir);
    }

    #[test]
    fn renders_selected_bottom_row_terminal_comment_strip_visible_and_tiny_safe() {
        use vix_core::{BufferKind, KeyCode, KeyEvent, TerminalCommentAnchor, TerminalSession};

        let config = Config::default();
        let theme = Theme::default();
        let mut state = AppState::new(VixBuffer::empty(), &config);

        // Total frame height = 12 -> 1 top border + 8 inner rows + 1 bottom border + 1 status + 1 cmd.
        // Fill all 8 visible rows (0..=7) and anchor a comment on the last visible row (row 7).
        let mut session = TerminalSession::new_headless(60, 8, "claude", BufferKind::Agent);
        session.feed_bytes(
            b"LINE_0\r\nLINE_1\r\nLINE_2\r\nLINE_3\r\nLINE_4\r\nLINE_5\r\nLINE_6\r\nBOTTOM_ROW",
        );
        session.add_comment_anchor(TerminalCommentAnchor {
            comment_id: 7,
            monotonic_row: 7,
            end_monotonic_row: 7,
            detached: false,
            in_alt_screen: false,
            line_text: "BOTTOM_ROW".to_string(),
            body: "bottom comment strip must stay visible".to_string(),
            resolved: false,
            delivered: false,
            author: "human".to_string(),
            store_path: None,
        });
        state.attach_terminal_session(session, None);
        state.dispatch(Command::ExitTerminalMode);

        // Start at top (`gg`), then jump via `]m` directly to the bottom-row comment!
        state.handle_key(KeyEvent::plain(KeyCode::Char('g')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('g')));
        state.handle_key(KeyEvent::plain(KeyCode::Char(']')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('m')));
        assert_eq!(state.terminal.as_ref().unwrap().vi_cursor_abs_pos().0, 7);

        let (buf, cursor) = render_to_buffer_and_cursor(&mut state, 62, 12);
        let rendered_rows: Vec<String> = (1..10u16).map(|y| get_line(&buf, y)).collect();
        let bottom_row_pos = rendered_rows
            .iter()
            .position(|l| l.contains("BOTTOM_ROW"))
            .expect("BOTTOM_ROW must remain visible inside the viewport");
        let strip_pos = rendered_rows
            .iter()
            .position(|l| l.contains("#7") && l.contains("bottom comment strip must stay visible"))
            .unwrap_or_else(|| {
                panic!(
                    "comment strip on selected bottom row must be visible, got:\n{}",
                    rendered_rows.join("\n")
                )
            });
        assert_eq!(
            strip_pos,
            bottom_row_pos + 1,
            "comment strip must appear immediately beneath BOTTOM_ROW"
        );
        assert_eq!(
            cursor,
            Some((0, 1 + bottom_row_pos as u16)),
            "Vi cursor must remain accurately positioned on BOTTOM_ROW"
        );

        // Tiny terminal safety: never panic even when selected comment strip exceeds pane height!
        for &(w, h) in &[(0, 0), (1, 1), (4, 3), (8, 3)] {
            let mut backend = TestBackend::new(w, h);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal
                .draw(|frame| render(frame, &state, &theme))
                .unwrap();
            backend = terminal.backend().clone();
            let _ = backend.buffer();
        }
    }

    #[test]
    fn renders_diagnostic_gutter_signs_without_shifting_text_column() {
        use vix_core::lsp::protocol::{DiagnosticSeverity, LspDiagnostic, LspPosition, LspRange};
        let buf = VixBuffer::from_text(
            "line1\nline2\nline3",
            Some(std::path::PathBuf::from("/usr/include/test.rs")),
        );
        let mut config = Config::default();
        config.lsp.diagnostics = true;
        config.lsp.languages.insert(
            vix_core::syntax::LanguageId::Rust,
            vix_core::config::LspLanguageConfig {
                enabled: true,
                cmd: None,
                root_markers: None,
                formatter: vix_core::config::FormatterSetting::InheritPreset,
                format_on_save: None,
            },
        );
        let mut state = AppState::new(buf, &config);

        let diags = vec![
            LspDiagnostic {
                range: LspRange {
                    start: LspPosition {
                        line: 0,
                        character: 0,
                    },
                    end: LspPosition {
                        line: 0,
                        character: 1,
                    },
                },
                severity: Some(DiagnosticSeverity::Warning),
                message: "w".to_string(),
            },
            LspDiagnostic {
                range: LspRange {
                    start: LspPosition {
                        line: 0,
                        character: 2,
                    },
                    end: LspPosition {
                        line: 0,
                        character: 3,
                    },
                },
                severity: Some(DiagnosticSeverity::Error),
                message: "e".to_string(),
            },
            LspDiagnostic {
                range: LspRange {
                    start: LspPosition {
                        line: 1,
                        character: 0,
                    },
                    end: LspPosition {
                        line: 1,
                        character: 1,
                    },
                },
                severity: Some(DiagnosticSeverity::Warning),
                message: "w2".to_string(),
            },
        ];

        state
            .lsp
            .diagnostics
            .insert(std::path::PathBuf::from("/usr/include/test.rs"), diags);

        let mut client = vix_core::lsp::client::LspClient::from_headless_streams(
            Box::new(std::io::empty()),
            Box::new(std::io::sink()),
            std::path::PathBuf::from("/usr/include"),
            "rust-analyzer".into(),
        );
        client.status = vix_core::lsp::client::ServerStatus::Ready;
        let active_doc = state.active_doc;
        state.attach_mock_lsp_for_test(active_doc, "rust-analyzer", client);

        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 40, 10);

        let (buffer, _) = render_to_buffer_and_cursor(&mut state, 80, 10);
        let l0 = get_line(&buffer, 1);
        assert!(l0.contains("• 1  line1"), "Line 0 was: {}", l0);

        let l1 = get_line(&buffer, 2);
        assert!(l1.contains("• 2  line2"), "Line 1 was: {}", l1);

        // Verify ASCII fallback renders E / W signs without shifting text column
        state.icon_style = "ascii".to_string();
        let (buf_ascii, _) = render_to_buffer_and_cursor(&mut state, 80, 10);
        let a0 = get_line(&buf_ascii, 1);
        let a1 = get_line(&buf_ascii, 2);
        assert!(a0.contains("E 1  line1"), "ASCII Line 0 was: {}", a0);
        assert!(a1.contains("W 2  line2"), "ASCII Line 1 was: {}", a1);

        let status = get_line(&buffer, 8);
        assert!(
            status.contains("LSP:rust-analyzer"),
            "Status was: {}",
            status
        );
        assert!(status.contains("E:1"), "Status was: {}", status);
        assert!(status.contains("W:2"), "Status was: {}", status);

        state.lsp.diagnostics.clear();
        let (buffer_empty, _) = render_to_buffer_and_cursor(&mut state, 80, 10);
        let status_empty = get_line(&buffer_empty, 8);
        assert!(!status_empty.contains("E:"), "Should not show E:0");
        assert!(!status_empty.contains("W:"), "Should not show W:0");
    }

    #[test]
    fn diagnostic_gutter_and_statusline_safe_on_tiny_terminals() {
        use vix_core::lsp::protocol::{DiagnosticSeverity, LspDiagnostic, LspPosition, LspRange};
        let buf = VixBuffer::from_text("abc\ndef\n", Some(std::path::PathBuf::from("test.rs")));
        let mut config = Config::default();
        config.lsp.diagnostics = true;
        config.lsp.languages.insert(
            vix_core::syntax::LanguageId::Rust,
            vix_core::config::LspLanguageConfig {
                enabled: true,
                cmd: None,
                root_markers: None,
                formatter: vix_core::config::FormatterSetting::InheritPreset,
                format_on_save: None,
            },
        );
        let mut state = AppState::new(buf, &config);

        state.lsp.diagnostics.insert(
            std::path::PathBuf::from("test.rs"),
            vec![LspDiagnostic {
                range: LspRange {
                    start: LspPosition {
                        line: 0,
                        character: 0,
                    },
                    end: LspPosition {
                        line: 0,
                        character: 1,
                    },
                },
                severity: Some(DiagnosticSeverity::Error),
                message: "err".to_string(),
            }],
        );

        let theme = Theme::default();

        for &(w, h) in &[(0, 0), (1, 1), (10, 2), (20, 4)] {
            let backend = ratatui::backend::TestBackend::new(w, h);
            let mut terminal = ratatui::Terminal::new(backend).unwrap();
            terminal
                .draw(|frame| render(frame, &state, &theme))
                .unwrap();
            let _ = terminal.backend().buffer();
        }
    }

    #[test]
    fn renders_hover_popup_without_covering_cursor_line_and_handles_wide_unicode_tiny_rects() {
        let buf = VixBuffer::from_text("fn main() {}", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        let hover = vix_core::lsp::ui_state::HoverPopupState {
            lines: vec![
                "```rust".into(),
                "fn main() {".into(),
                "}".into(),
                "```".into(),
                "Some CJK 👨‍👩‍👧‍👦 🦀".into(),
            ],
            scroll: 0,

            max_scroll: None,
            focused: true,
            anchor_line: 0,
            anchor_col: 0,
        };
        state.hover_popup = Some(hover);

        let theme = Theme::default();
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();

        terminal
            .draw(|f| {
                render(f, &state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect::<Vec<_>>()
            .join("");
        assert!(content.contains("Some CJK"));
    }

    #[test]
    fn renders_lsp_picker_locations_and_diagnostics_with_preview_and_tiny_safety() {
        let buf = VixBuffer::from_text("fn main() {}", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        let items = vec![vix_core::lsp::ui_state::LspPickerItem {
            path: std::path::PathBuf::from("src/main.rs"),
            line: 1,
            col: 1,
            label: "Error: something went wrong".into(),
            detail: "".into(),
            severity: Some(vix_core::lsp::protocol::DiagnosticSeverity::Error),
        }];

        state.lsp_picker = Some(vix_core::lsp::ui_state::LspPickerState::new(
            vix_core::lsp::ui_state::LspPickerKind::Diagnostics {
                scope: vix_core::lsp::ui_state::DiagnosticScope::Buffer,
            },
            items,
        ));
        state.mode = Mode::LspPicker;

        let theme = Theme::default();

        for (w, h) in [(100, 30), (40, 12), (10, 3), (0, 0)] {
            let backend = ratatui::backend::TestBackend::new(w, h);
            let mut terminal = ratatui::Terminal::new(backend).unwrap();
            terminal
                .draw(|f| {
                    render(f, &state, &theme);
                })
                .unwrap();
            if w > 0 {
                let buffer = terminal.backend().buffer();
                let content = buffer
                    .content()
                    .iter()
                    .map(|c| c.symbol())
                    .collect::<Vec<_>>()
                    .join("");
                if w == 100 {
                    assert!(content.contains("Buffer"));
                    assert!(content.contains("Error: something went wr"));
                    assert!(!content.contains('╭'));
                }
            }
        }
    }

    #[test]
    fn renders_hover_popup_with_large_scroll_does_not_panic() {
        use vix_core::config::Config;
        let buf = VixBuffer::from_text("fn main() {}", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        let hover = vix_core::lsp::ui_state::HoverPopupState {
            lines: vec!["line 1".into(), "line 2".into(), "line 3".into()],
            scroll: 999,
            max_scroll: None,
            focused: true,
            anchor_line: 0,
            anchor_col: 0,
        };
        state.hover_popup = Some(hover);

        let theme = Theme::default();
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();

        terminal.draw(|f| render(f, &state, &theme)).unwrap();
    }

    #[test]
    fn hover_popup_shrinks_and_displays_scroll_hint() {
        use vix_core::config::Config;
        let buf = VixBuffer::from_text("fn main() {\n\n\n\n\n\n\n}", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        let mut lines = Vec::new();
        for i in 0..25 {
            lines.push(format!("line {}", i));
        }

        let hover = vix_core::lsp::ui_state::HoverPopupState {
            lines,
            scroll: 5,
            max_scroll: None,
            focused: true,
            anchor_line: 5,
            anchor_col: 0,
        };
        state.hover_popup = Some(hover);

        let theme = Theme::default();
        let backend = ratatui::backend::TestBackend::new(80, 14);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();

        terminal.draw(|f| render(f, &state, &theme)).unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect::<Vec<_>>()
            .join("");
        assert!(content.contains("[6-"));
    }

    #[test]
    fn render_lsp_picker_centers_preview_around_match() {
        use vix_core::config::Config;
        let buf = VixBuffer::from_text("fn main() {}", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        let mut preview_lines = Vec::new();
        for i in 0..30 {
            preview_lines.push(vix_core::global_search::PreviewLine {
                line_num: i + 1,
                text: format!("preview line {}", i + 1),
                is_match: i == 21,
                match_byte_range: Some((0, 0)),
            });
        }

        let items = vec![vix_core::lsp::ui_state::LspPickerItem {
            path: std::path::PathBuf::from("src/main.rs"),
            line: 22,
            col: 1,
            label: "Match here".into(),
            detail: "".into(),
            severity: None,
        }];

        let mut picker = vix_core::lsp::ui_state::LspPickerState::new(
            vix_core::lsp::ui_state::LspPickerKind::Locations {
                title: "Ref".into(),
            },
            items,
        );
        picker.preview_lines = preview_lines;

        state.lsp_picker = Some(picker);
        state.mode = Mode::LspPicker;

        let theme = Theme::default();
        let backend = ratatui::backend::TestBackend::new(100, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();

        terminal.draw(|f| render(f, &state, &theme)).unwrap();
        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect::<Vec<_>>()
            .join("");

        assert!(content.contains("preview line 22"));
    }

    #[test]
    fn renders_hide_cursor_on_hover_focused() {
        use vix_core::config::Config;
        let buf = VixBuffer::from_text("fn main() {}", None);
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        let hover = vix_core::lsp::ui_state::HoverPopupState {
            lines: vec!["line 1".into()],
            scroll: 0,

            max_scroll: None,
            focused: true,
            anchor_line: 0,
            anchor_col: 0,
        };
        state.hover_popup = Some(hover);

        let theme = Theme::default();
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();

        terminal.draw(|f| render(f, &state, &theme)).unwrap();
    }

    #[test]
    fn single_pane_renders_borderless_pipe_free_gutter_and_cursorline() {
        let buf = VixBuffer::from_text(
            "let alpha = 1;\nlet beta = 2;\nlet gamma = 3;",
            Some(PathBuf::from("src/main.rs")),
        );
        let config = Config {
            theme: "opencode".to_string(),
            icons: "ascii".to_string(),
            ..Config::default()
        };
        let mut state = AppState::new(buf, &config);
        let theme = crate::resolve_theme(&state);
        let (rendered, cursor) = render_to_buffer_and_cursor(&mut state, 80, 24);

        // Row 0: quiet top bar on bg_crust, active tab flush on bg_base, zero `│` or `|` pipes
        let row0 = get_line(&rendered, 0);
        assert!(
            !row0.contains('│') && !row0.contains('|'),
            "top bar must contain zero pipe characters, got: {row0:?}"
        );
        assert!(
            row0.contains("main.rs"),
            "top bar must display active buffer title, got: {row0:?}"
        );
        assert_eq!(rendered.cell((0, 0)).unwrap().bg, theme.bg_crust);
        let has_flush_active_tab =
            (0..80).any(|x| rendered.cell((x, 0)).unwrap().bg == theme.bg_base);
        assert!(
            has_flush_active_tab,
            "active tab on row 0 must use flush theme.bg_base"
        );

        // Row 1 (single pane, multi_pane == false): immediately renders line 1 without border or header
        let row1 = get_line(&rendered, 1);
        assert!(
            !row1.contains('╭') && !row1.contains('╮') && !row1.contains('│'),
            "single pane row 1 must have zero borders or gutter pipes, got: {row1:?}"
        );
        assert!(
            row1.starts_with("  1  let alpha = 1;"),
            "expected pipe-free gutter `  1  ` followed by text on row 1, got: {row1:?}"
        );

        // Active line number uses bold fg_primary, and cursorline_bg spans gutter + text on row 1
        let line_num_cell = rendered.cell((2, 1)).unwrap();
        assert_eq!(line_num_cell.symbol(), "1");
        assert_eq!(line_num_cell.fg, theme.fg_primary);
        assert!(line_num_cell.modifier.contains(Modifier::BOLD));

        for x in 0..80 {
            assert_eq!(
                rendered.cell((x, 1)).unwrap().bg,
                theme.cursorline_bg,
                "cursor row cell ({x}, 1) must carry theme.cursorline_bg"
            );
            assert_eq!(
                rendered.cell((x, 2)).unwrap().bg,
                theme.bg_base,
                "non-cursor row cell ({x}, 2) must carry theme.bg_base"
            );
        }

        assert_eq!(cursor, Some((5, 1)));
    }

    #[test]
    fn vertical_split_renders_hairline_divider_and_split_headers() {
        let buf1 = VixBuffer::from_text("left_code_line", Some(PathBuf::from("src/left.rs")));
        let buf2 = VixBuffer::from_text("right_code_line", Some(PathBuf::from("src/right.rs")));
        let config = Config {
            theme: "opencode".to_string(),
            ..Config::default()
        };
        let mut state = AppState::from_buffers(vec![buf1, buf2], &config);
        state.dispatch(Command::SplitPane {
            axis: vix_core::SplitAxis::Vertical,
            path: None,
        });
        state.dispatch(Command::NextBuffer);

        let theme = crate::resolve_theme(&state);
        let (rendered, _) = render_to_buffer_and_cursor(&mut state, 80, 24);

        let ws_rect = vix_core::LayoutRect {
            x: 0,
            y: 1,
            width: 80,
            height: 21,
        };
        let dividers = state.layout.compute_dividers(ws_rect);
        assert_eq!(dividers.len(), 1);
        let div_x = dividers[0].1.x;
        assert_eq!(div_x, 40);

        // Every cell in the 1-col vertical divider rect renders `▏` in border_subtle on bg_base
        for y in ws_rect.y..ws_rect.bottom() {
            let cell = rendered.cell((div_x, y)).unwrap();
            assert_eq!(
                cell.symbol(),
                "▏",
                "expected hairline `▏` at ({div_x}, {y}), got {:?}",
                cell.symbol()
            );
            assert_eq!(cell.fg, theme.border_subtle);
            assert_eq!(cell.bg, theme.bg_base);
        }

        // Row 1 renders quiet 1-row split headers on both panes (no rounded corners)
        let row1 = get_line(&rendered, 1);
        assert!(!row1.contains('╭') && !row1.contains('╮'));
        let left_hdr: String = (0..div_x)
            .map(|x| rendered.cell((x, 1)).unwrap().symbol())
            .collect();
        let right_hdr: String = ((div_x + 1)..80)
            .map(|x| rendered.cell((x, 1)).unwrap().symbol())
            .collect();
        assert!(
            left_hdr.contains("left.rs"),
            "expected left split header to mention left.rs, got {left_hdr:?}"
        );
        assert!(
            right_hdr.contains("right.rs"),
            "expected right split header to mention right.rs, got {right_hdr:?}"
        );

        // Row 2 starts code content on both panes
        let left_code: String = (0..div_x)
            .map(|x| rendered.cell((x, 2)).unwrap().symbol())
            .collect();
        let right_code: String = ((div_x + 1)..80)
            .map(|x| rendered.cell((x, 2)).unwrap().symbol())
            .collect();
        assert!(
            left_code.contains("left_code_line"),
            "expected left code on row 2, got {left_code:?}"
        );
        assert!(
            right_code.contains("right_code_line"),
            "expected right code on row 2, got {right_code:?}"
        );
    }

    #[test]
    fn sidebar_renders_borderless_surface_in_opaque_and_hairline_in_transparent() {
        let buf = VixBuffer::from_text("fn main() {}", Some(PathBuf::from("src/main.rs")));
        let config = Config {
            theme: "opencode".to_string(),
            ..Config::default()
        };
        let mut state = AppState::new(buf, &config);
        state.mode = Mode::Explorer;
        state.sidebar = vix_core::SidebarKind::Files;
        state.explorer.visible = true;
        state.explorer.entries = vec![vix_core::ExplorerEntry {
            path: PathBuf::from("src/main.rs"),
            name: "main.rs".to_string(),
            is_dir: false,
            depth: 0,
            expanded: false,
        }];

        let areas = crate::compute_workspace_areas_full(Rect::new(0, 0, 80, 24), true, true);
        let exp_rect = areas.explorer.expect("sidebar rect");
        assert_eq!(exp_rect, Rect::new(0, 1, 28, 21));

        // 1. Opaque mode: pure bg_mantle surface separation, zero box borders, right col is bg_mantle
        state.transparent_bg = false;
        let opaque_theme = crate::resolve_theme(&state);
        let (opaque_buf, _) = render_to_buffer_and_cursor(&mut state, 80, 24);

        for y in exp_rect.y..exp_rect.bottom() {
            for x in exp_rect.x..exp_rect.right() {
                let sym = opaque_buf.cell((x, y)).unwrap().symbol();
                assert!(
                    !matches!(sym, "│" | "╭" | "╮" | "╰" | "╯" | "─" | "▏"),
                    "opaque sidebar must have zero wireframe/divider chars at ({x}, {y}), got {sym:?}"
                );
            }
            assert_eq!(
                opaque_buf.cell((exp_rect.right() - 1, y)).unwrap().bg,
                opaque_theme.bg_mantle,
                "opaque sidebar rightmost col at y={y} should use bg_mantle"
            );
        }

        // Top switcher row (`y = 1`) has lowercase `files`, `git`, `inbox`
        let tabs_line: String = (exp_rect.x..exp_rect.right())
            .map(|x| opaque_buf.cell((x, exp_rect.y)).unwrap().symbol())
            .collect();
        assert!(
            tabs_line.contains("files") && tabs_line.contains("git") && tabs_line.contains("inbox"),
            "expected lowercase switcher tabs, got {tabs_line:?}"
        );

        // 2. Transparent mode: rightmost column of exp_rect renders faint `▏` hairline
        state.transparent_bg = true;
        let trans_theme = crate::resolve_theme(&state);
        let (trans_buf, _) = render_to_buffer_and_cursor(&mut state, 80, 24);
        let div_col = exp_rect.right() - 1;
        for y in exp_rect.y..exp_rect.bottom() {
            let cell = trans_buf.cell((div_col, y)).unwrap();
            assert_eq!(
                cell.symbol(),
                "▏",
                "transparent sidebar must render `▏` at ({div_col}, {y}), got {:?}",
                cell.symbol()
            );
            assert_eq!(cell.fg, trans_theme.border_subtle);
        }
    }

    #[test]
    fn tiny_terminal_sizes_never_panic_across_modes() {
        let sizes = [(0, 0), (1, 1), (4, 2), (19, 3), (20, 4)];
        let config = Config {
            theme: "opencode".to_string(),
            ..Config::default()
        };

        for &(w, h) in &sizes {
            // 1. Normal mode (with CJK + ZWJ emoji + combining accents)
            let mut st_normal = AppState::new(
                VixBuffer::from_text(
                    "日本語 👨‍👩‍👧‍👦 cafe\u{0301}\nline 2",
                    Some(PathBuf::from("main.rs")),
                ),
                &config,
            );
            let _ = render_to_buffer_and_cursor(&mut st_normal, w, h);

            // 2. Explorer sidebar (opaque & transparent)
            for transparent in [false, true] {
                let mut st_exp = AppState::new(
                    VixBuffer::from_text("code", Some(PathBuf::from("main.rs"))),
                    &config,
                );
                st_exp.transparent_bg = transparent;
                st_exp.mode = Mode::Explorer;
                st_exp.sidebar = vix_core::SidebarKind::Files;
                st_exp.explorer.visible = true;
                st_exp.explorer.entries = vec![vix_core::ExplorerEntry {
                    path: PathBuf::from("目录/👨‍👩‍👧‍👦.rs"),
                    name: "👨‍👩‍👧‍👦.rs".to_string(),
                    is_dir: false,
                    depth: 1,
                    expanded: false,
                }];
                let _ = render_to_buffer_and_cursor(&mut st_exp, w, h);
            }

            // 3. GitSidebar & GitDiff
            let mut st_git = AppState::new(VixBuffer::empty(), &config);
            st_git.sidebar = vix_core::SidebarKind::Git;
            st_git.git.active = true;
            st_git.git.branch = "feat/日本語".to_string();
            st_git.mode = Mode::GitSidebar;
            let _ = render_to_buffer_and_cursor(&mut st_git, w, h);
            st_git.mode = Mode::GitDiff;
            let _ = render_to_buffer_and_cursor(&mut st_git, w, h);

            // 4. AgentsSidebar
            let mut st_agents = AppState::new(VixBuffer::from_text("code", None), &config);
            let s_agent = vix_core::TerminalSession::new_headless(
                20,
                4,
                "claude",
                vix_core::BufferKind::Agent,
            );
            st_agents.attach_terminal_session(s_agent, None);
            st_agents.dispatch(Command::ToggleAgentsPanel);
            let _ = render_to_buffer_and_cursor(&mut st_agents, w, h);

            // 5. Terminal mode
            let mut st_term = AppState::new(VixBuffer::empty(), &config);
            let mut s_term = vix_core::TerminalSession::new_headless(
                20,
                4,
                "/bin/sh",
                vix_core::BufferKind::Terminal,
            );
            s_term.feed_bytes("日本語 👨‍👩‍👧‍👦".as_bytes());
            st_term.attach_terminal_session(s_term, None);
            let _ = render_to_buffer_and_cursor(&mut st_term, w, h);

            // 6. Vertical splits
            let mut st_split = AppState::new(
                VixBuffer::from_text("left\nline2", Some(PathBuf::from("a.rs"))),
                &config,
            );
            st_split.dispatch(Command::SplitPane {
                axis: vix_core::SplitAxis::Vertical,
                path: None,
            });
            let _ = render_to_buffer_and_cursor(&mut st_split, w, h);
        }
    }

    #[test]
    fn picker_modal_dims_backdrop_and_renders_borderless_elevated_surface() {
        use vix_core::picker::{PickerItem, PickerKind, PickerState};

        let buf = VixBuffer::from_text(
            "fn main() {\n    let x = 42;\n}\n",
            Some(PathBuf::from("src/main.rs")),
        );
        let config = Config {
            theme: "opencode".to_string(),
            ..Config::default()
        };
        let mut state = AppState::new(buf, &config);
        let items = vec![
            PickerItem {
                label: "src/main.rs".to_string(),
                path: Some(PathBuf::from("src/main.rs")),
                doc_id: None,
                badge: String::new(),
                kind_tag: None,
                workspace_id: None,
                detail: None,
            },
            PickerItem {
                label: "src/lib.rs".to_string(),
                path: Some(PathBuf::from("src/lib.rs")),
                doc_id: None,
                badge: String::new(),
                kind_tag: None,
                workspace_id: None,
                detail: None,
            },
        ];
        state.picker = Some(PickerState::new(PickerKind::Files, items));
        state.mode = Mode::Picker;

        let theme = Theme::opencode();
        let (rendered, cursor) = render_to_buffer_and_cursor(&mut state, 80, 24);
        assert!(cursor.is_some());

        // Modal geometry at 80x24: modal_w=60 (x=10..70), modal_h=16 (y=4..20)
        let modal_rect = Rect::new(10, 4, 60, 16);

        for y in 0..24u16 {
            for x in 0..80u16 {
                let cell = rendered.cell((x, y)).unwrap();
                let sym = cell.symbol();
                assert!(
                    !matches!(sym, "╭" | "╮" | "╰" | "╯"),
                    "picker modal must render zero wireframe rounded corners at ({x}, {y}), got {sym:?}"
                );
                let inside = x >= modal_rect.x
                    && x < modal_rect.right()
                    && y >= modal_rect.y
                    && y < modal_rect.bottom();
                if !inside {
                    assert!(
                        cell.modifier.contains(Modifier::DIM),
                        "backdrop cell ({x}, {y}) outside modal_rect must carry Modifier::DIM"
                    );
                    assert_eq!(
                        cell.bg, theme.bg_crust,
                        "opaque backdrop cell ({x}, {y}) must carry theme.bg_crust"
                    );
                } else {
                    assert!(
                        !cell.modifier.contains(Modifier::DIM),
                        "cell ({x}, {y}) inside modal_rect must not be dimmed"
                    );
                    assert!(
                        cell.bg == theme.bg_elevated
                            || cell.bg == theme.bg_surface0
                            || cell.bg == theme.selection_bg
                            || cell.bg == theme.normal_accent,
                        "modal cell ({x}, {y}) must use elevated/surface0/selection/accent bg, got {:?}",
                        cell.bg
                    );
                }
            }
        }

        // Header shows title + muted "esc" right; input row uses bg_surface0
        let full: String = (0..24)
            .map(|y| get_line(&rendered, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            full.contains("Find Files") && full.contains("esc"),
            "expected Find Files title and esc hint in modal:\n{full}"
        );
        let has_surface0_input = (modal_rect.y..modal_rect.bottom()).any(|y| {
            (modal_rect.x..modal_rect.right())
                .any(|x| rendered.cell((x, y)).unwrap().bg == theme.bg_surface0)
        });
        assert!(
            has_surface0_input,
            "expected bg_surface0 query bar inside picker modal"
        );

        // Transparent mode preserves Color::Reset on backdrop while dimming foreground glyphs
        state.transparent_bg = true;
        let (trans_buf, _) = render_to_buffer_and_cursor(&mut state, 80, 24);
        let backdrop_cell = trans_buf.cell((2, 1)).unwrap();
        assert!(backdrop_cell.modifier.contains(Modifier::DIM));
        assert_eq!(backdrop_cell.bg, ratatui::style::Color::Reset);
        assert_eq!(
            trans_buf.cell((modal_rect.x, modal_rect.y)).unwrap().bg,
            theme.bg_elevated
        );

        // Narrow 14x6 and 12x5 + wide CJK/emoji queries never panic or overflow modal_rect
        state.transparent_bg = false;
        for ch in "日本語_👨‍👩‍👧‍👦_long_query_tail".chars() {
            state.dispatch(Command::PickerPushChar(ch));
        }
        for &(w, h) in &[(14, 6), (12, 5), (8, 4)] {
            let (_, tiny_cursor) = render_to_buffer_and_cursor(&mut state, w, h);
            if let Some((cx, cy)) = tiny_cursor {
                assert!(cx < w && cy < h, "cursor ({cx}, {cy}) overflowed {w}x{h}");
            }
        }
    }

    #[test]
    fn attention_toast_renders_borderless_with_left_accent_inside_workspace() {
        use vix_core::{AttentionKind, AttentionToast, DocId};

        let config = Config {
            theme: "opencode".to_string(),
            ..Config::default()
        };
        let mut state = AppState::new(VixBuffer::from_text("fn main() {}\n", None), &config);
        state.attention_toast = Some(AttentionToast {
            doc_id: DocId(2),
            title: "claude".to_string(),
            message: "Permission needed".to_string(),
            kind: AttentionKind::Permission,
        });

        let theme = Theme::opencode();
        let areas = crate::compute_workspace_areas_full(Rect::new(0, 0, 80, 24), false, true);
        let (buf, _) = render_to_buffer_and_cursor(&mut state, 80, 24);

        // Zero box borders anywhere on the frame
        for y in 0..24u16 {
            for x in 0..80u16 {
                let sym = buf.cell((x, y)).unwrap().symbol();
                assert!(
                    !matches!(sym, "╭" | "╮" | "╰" | "╯" | "│"),
                    "toast must not render wireframe border char {sym:?} at ({x}, {y})"
                );
            }
        }

        // Find all cells with bg_surface0: must form a 2-row rect inset inside top-right of areas.workspace
        let mut surface_rows = Vec::new();
        for y in 0..24u16 {
            let xs: Vec<u16> = (0..80u16)
                .filter(|&x| buf.cell((x, y)).unwrap().bg == theme.bg_surface0)
                .collect();
            if !xs.is_empty() {
                surface_rows.push((y, *xs.first().unwrap(), *xs.last().unwrap()));
            }
        }
        assert_eq!(
            surface_rows.len(),
            2,
            "expected compact 2-row bg_surface0 attention banner, got rows: {surface_rows:?}"
        );
        let (y0, x_start, x_end) = surface_rows[0];
        let (y1, x_start1, x_end1) = surface_rows[1];
        assert_eq!(y1, y0 + 1);
        assert_eq!(x_start, x_start1);
        assert_eq!(x_end, x_end1);
        assert!(
            y0 >= areas.workspace.y && y1 < areas.workspace.bottom(),
            "toast rows {y0}..={y1} must stay strictly inside workspace {:?}",
            areas.workspace
        );
        assert_eq!(
            x_end,
            areas.workspace.right() - 3,
            "toast right edge should be inset 2 columns from workspace right edge"
        );

        // Leftmost cell of both rows renders warm `▎` accent bar
        for y in [y0, y1] {
            let bar_cell = buf.cell((x_start, y)).unwrap();
            assert_eq!(bar_cell.symbol(), "▎");
            assert!(
                bar_cell.fg == theme.command_accent || bar_cell.fg == theme.error_fg,
                "expected warm accent bar fg on row {y}, got {:?}",
                bar_cell.fg
            );
        }

        let toast_text: String = [y0, y1]
            .into_iter()
            .map(|y| get_line(&buf, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            toast_text.contains("claude") && toast_text.contains("Permission needed"),
            "expected toast title and message in banner:\n{toast_text}"
        );
    }

    #[test]
    fn git_sidebar_file_with_review_comment_fills_row_at_narrow_widths() {
        for path in ["src/foo.rs", "src/日本語_foo.rs"] {
            let config = Config {
                theme: "opencode".to_string(),
                ..Config::default()
            };
            let mut state = AppState::new(VixBuffer::from_text("fn main() {}\n", None), &config);
            state.mode = Mode::GitSidebar;
            state.sidebar = vix_core::SidebarKind::Git;
            state.git.active = true;
            state.git.review.add(
                path.to_string(),
                10,
                vix_core::ReviewSide::New,
                "+let x = 1;".to_string(),
                "reviewer".to_string(),
                "Check narrow sidebar fill".to_string(),
            );
            state.git.sidebar_items =
                vec![vix_core::GitSidebarItem::File(vix_core::GitFileEntry {
                    path: path.to_string(),
                    status_char: 'M',
                    section: vix_core::GitSection::Staged,
                })];
            state.git.sidebar_selected = 0;

            for icon_style in ["nerd", "ascii"] {
                state.icon_style = icon_style.to_string();

                // Verify narrow sidebar widths (including width=20 where exp_rect.width=10, and 22..=26
                // where max_w=10..=12 previously fell inside `max_w <= prefix_len`).
                for width in [20u16, 22, 24, 26] {
                    for transparent_bg in [true, false] {
                        state.transparent_bg = transparent_bg;
                        let theme = crate::resolve_theme(&state);
                        let areas = crate::compute_workspace_areas_full(
                            Rect::new(0, 0, width, 10),
                            true,
                            state.tabline,
                        );
                        let exp_rect = areas.explorer.expect("sidebar visible at width >= 20");
                        if width == 20 {
                            assert_eq!(exp_rect.width, 10);
                        }
                        let sl = crate::compute_sidebar_layout(exp_rect, transparent_bg);
                        let (buf, _) = render_to_buffer_and_cursor(&mut state, width, 10);
                        let row_y = sl.body.y;

                        let right_pad = u16::from(!transparent_bg && sl.body.width >= 4);
                        let expected_fill_w = sl.body.width.saturating_sub(right_pad);
                        if transparent_bg {
                            assert_eq!(expected_fill_w, sl.body.width);
                        }

                        let fill_end = sl.body.x + expected_fill_w;
                        let mut x = sl.body.x;
                        while x < fill_end {
                            let cell = buf.cell((x, row_y)).unwrap();
                            assert_eq!(
                                cell.bg, theme.bg_surface0,
                                "path={path} width={width} transparent={transparent_bg} icons={icon_style}: unpainted cell at x={x}"
                            );
                            let sym_w =
                                unicode_width::UnicodeWidthStr::width(cell.symbol()).max(1) as u16;
                            assert!(
                                x + sym_w <= fill_end,
                                "wide glyph {:?} at x={x} overflowed fill_end={fill_end}",
                                cell.symbol()
                            );
                            x += sym_w;
                        }
                        if !transparent_bg {
                            assert_eq!(
                                buf.cell((exp_rect.right() - 1, row_y)).unwrap().bg,
                                theme.bg_mantle,
                                "opaque right breathing col must stay bg_mantle"
                            );
                        }
                        for wx in areas.workspace.x..areas.workspace.right() {
                            assert_ne!(
                                buf.cell((wx, row_y)).unwrap().bg,
                                theme.bg_surface0,
                                "sidebar row bg overflowed into workspace at x={wx}"
                            );
                        }
                    }
                }

                // Tiny widths 4..=12 never panic or overflow
                for w in 4u16..=12 {
                    let _ = render_to_buffer_and_cursor(&mut state, w, 6);
                }
            }
        }
    }

    #[test]
    fn picker_modal_preserves_zwj_and_combining_clusters_when_highlighting_matches() {
        use vix_core::picker::{PickerItem, PickerKind, PickerState};

        let config = Config {
            theme: "opencode".to_string(),
            ..Config::default()
        };
        let mut state = AppState::new(VixBuffer::from_text("fn main() {}\n", None), &config);
        let items = vec![
            PickerItem {
                label: "👨‍👩‍👧‍👦_app.rs".to_string(),
                path: Some(PathBuf::from("👨‍👩‍👧‍👦_app.rs")),
                doc_id: None,
                badge: String::new(),
                kind_tag: None,
                workspace_id: None,
                detail: None,
            },
            PickerItem {
                label: "cafe\u{0301}.rs".to_string(),
                path: Some(PathBuf::from("cafe\u{0301}.rs")),
                doc_id: None,
                badge: String::new(),
                kind_tag: None,
                workspace_id: None,
                detail: None,
            },
        ];
        state.picker = Some(PickerState::new(PickerKind::Files, items));
        state.mode = Mode::Picker;
        let theme = Theme::opencode();

        // 1. Match "app" in "👨‍👩‍👧‍👦_app.rs": ZWJ emoji stays intact in one cluster cell, "app" highlighted
        for ch in "app".chars() {
            state.dispatch(Command::PickerPushChar(ch));
        }
        let (buf_zwj, _) = render_to_buffer_and_cursor(&mut state, 80, 24);
        let mut found_zwj = false;
        let mut found_highlighted_app = false;
        for y in 0..24u16 {
            for x in 0..80u16 {
                let cell = buf_zwj.cell((x, y)).unwrap();
                if cell.symbol() == "👨‍👩‍👧‍👦" {
                    found_zwj = true;
                    assert_eq!(cell.fg, theme.fg_primary);
                }
                if cell.symbol() == "a"
                    && x + 2 < 80
                    && buf_zwj.cell((x + 1, y)).unwrap().symbol() == "p"
                    && buf_zwj.cell((x + 2, y)).unwrap().symbol() == "p"
                    && cell.fg == theme.command_accent
                {
                    found_highlighted_app = true;
                    assert!(cell.modifier.contains(Modifier::BOLD));
                }
            }
        }
        assert!(found_zwj, "expected intact ZWJ family cluster in picker");
        assert!(
            found_highlighted_app,
            "expected highlighted `app` match after ZWJ cluster"
        );

        // 2. Match "cafe" in "cafe\u{0301}.rs" ("café.rs"): base 'e' + U+0301 stay in one highlighted cluster
        for _ in 0..3 {
            state.dispatch(Command::PickerBackspace);
        }
        for ch in "cafe".chars() {
            state.dispatch(Command::PickerPushChar(ch));
        }
        let (buf_comb, _) = render_to_buffer_and_cursor(&mut state, 80, 24);
        let mut found_combined_e = false;
        for y in 0..24u16 {
            for x in 0..80u16 {
                let cell = buf_comb.cell((x, y)).unwrap();
                if cell.symbol() == "e\u{0301}" {
                    found_combined_e = true;
                    assert_eq!(
                        cell.fg, theme.command_accent,
                        "combining cluster `e\\u{{0301}}` must highlight as one unit"
                    );
                    assert!(cell.modifier.contains(Modifier::BOLD));
                }
            }
        }
        assert!(
            found_combined_e,
            "expected intact `e\\u{{0301}}` combining cluster in picker"
        );
    }

    #[test]
    fn idle_footer_hints_for_insert_and_terminal_modes() {
        let row_string = |buf: &ratatui::buffer::Buffer, y: u16| -> String {
            (0..buf.area.width)
                .map(|x| buf.cell((x, y)).unwrap().symbol())
                .collect()
        };
        let mut state = AppState::new(
            vix_core::Buffer::from_text("hello\n", None),
            &Config::default(),
        );
        state.mode = Mode::Insert;
        let (buf_ins, _) = render_to_buffer_and_cursor(&mut state, 80, 24);
        let footer_ins = row_string(&buf_ins, 23);
        assert!(
            footer_ins.contains("esc normal")
                && footer_ins.contains("tab indent")
                && footer_ins.contains("bksp delete"),
            "unexpected Insert footer hints: {footer_ins:?}"
        );
        assert!(
            !footer_ins.contains("ctrl+s"),
            "Insert footer must not advertise unbound ctrl+s: {footer_ins:?}"
        );

        let term = vix_core::TerminalSession::new_headless(
            80,
            24,
            "/bin/sh",
            vix_core::BufferKind::Terminal,
        );
        state.terminal = Some(term);
        state.mode = Mode::Terminal;
        let (buf_term, _) = render_to_buffer_and_cursor(&mut state, 80, 24);
        let footer_term = row_string(&buf_term, 23);
        assert!(
            footer_term.contains("ctrl+space scrollback")
                && footer_term.contains("ctrl+\\ ctrl+n normal"),
            "unexpected Terminal footer hints: {footer_term:?}"
        );
        assert!(
            !footer_term.contains("spc a"),
            "Terminal footer must not advertise spc a: {footer_term:?}"
        );
    }

    fn render_hub_to_buffer(
        hub: &vix_core::WorkspaceHub,
        width: u16,
        height: u16,
    ) -> ratatui::buffer::Buffer {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        let theme = Theme::default();
        terminal
            .draw(|frame| {
                render_hub(frame, hub, &theme);
            })
            .unwrap();
        terminal.backend().buffer().clone()
    }

    #[test]
    fn render_tabline_shows_workspace_name_slot_count_and_cross_workspace_urgent_dot() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("vix_render_ws_{ts}"));
        let root1 = base.join("alpha");
        let root2 = base.join("beta");
        std::fs::create_dir_all(&root1).unwrap();
        std::fs::create_dir_all(&root2).unwrap();

        let mut ws1 = AppState::new_in(root1.clone(), vec![VixBuffer::empty()], &Config::default());
        let mut s1 =
            vix_core::TerminalSession::new_headless(80, 24, "claude", vix_core::BufferKind::Agent);
        s1.feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=Allow?\x07");
        ws1.attach_terminal_session(s1, None);

        let mut hub = vix_core::WorkspaceHub::from_single(ws1);
        hub.dispatch(Command::AddWorkspace {
            path: root2.clone(),
        });
        hub.sync_active_ui_snapshot();

        let buf = render_hub_to_buffer(&hub, 100, 24);
        let top_row = get_line(&buf, 0);
        let ws2_name = root2.file_name().unwrap().to_string_lossy();
        assert!(
            top_row.contains(ws2_name.as_ref()),
            "expected WS2 name {ws2_name:?} in top row: {top_row:?}"
        );
        assert!(
            top_row.contains("[2/2]") || top_row.contains("2/2"),
            "expected 2/2 slot indicator in top row: {top_row:?}"
        );
        assert!(
            top_row.contains("• 1") || top_row.contains("* 1"),
            "expected cross-workspace urgent badge in top row: {top_row:?}"
        );

        let theme = Theme::default();
        let dot_col = top_row.find('•').or_else(|| top_row.find('*')).unwrap() as u16;
        let dot_cell = buf.cell((dot_col, 0)).unwrap();
        assert_eq!(dot_cell.fg, theme.command_accent);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn render_workspace_picker_modal_and_wide_summary_preview() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root_cjk = std::env::temp_dir().join(format!("vix_ws_日本語_👨‍👩‍👧_{ts}"));
        std::fs::create_dir_all(&root_cjk).unwrap();
        let ws = AppState::new_in(
            root_cjk.clone(),
            vec![VixBuffer::empty()],
            &Config::default(),
        );
        let mut hub = vix_core::WorkspaceHub::from_single(ws);
        hub.dispatch(Command::OpenPicker(vix_core::PickerKind::Workspaces));

        let wide = render_hub_to_buffer(&hub, 100, 26);
        let wide_screen = (0..26)
            .map(|y| get_line(&wide, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            wide_screen.contains("Workspaces"),
            "expected Workspaces title: {wide_screen}"
        );
        assert!(
            wide_screen.contains("switch") && wide_screen.contains("cancel"),
            "expected two-tone footer hints: {wide_screen}"
        );
        assert!(
            wide_screen.contains("Path:") && wide_screen.contains("Open buffers:"),
            "expected right-hand summary preview on wide terminal: {wide_screen}"
        );
        assert!(
            wide_screen.contains('▏'),
            "expected subtle divider between list and preview: {wide_screen}"
        );

        // Must never panic on tiny terminals with CJK/ZWJ workspace names.
        for (w, h) in [(0, 0), (1, 1), (4, 2), (15, 5), (24, 8)] {
            let _ = render_hub_to_buffer(&hub, w, h);
        }

        let _ = std::fs::remove_dir_all(&root_cjk);
    }

    #[test]
    fn render_welcome_screen_lists_recent_workspaces_1_to_5() {
        let mut state = AppState::new(VixBuffer::empty(), &Config::default());
        state.wrap = false;
        state.recent_workspaces_snapshot = vec![
            vix_core::workspace_hub::RecentWorkspaceEntry {
                id: vix_core::workspace_hub::WorkspaceId("1".into()),
                name: "vix".into(),
                root_dir: std::path::PathBuf::from("/tmp/dev/vix"),
                branch_hint: Some("main".into()),
                waiting_count: 1,
                is_active: true,
                is_live: true,
            },
            vix_core::workspace_hub::RecentWorkspaceEntry {
                id: vix_core::workspace_hub::WorkspaceId("2".into()),
                name: "docs".into(),
                root_dir: std::path::PathBuf::from("/tmp/dev/docs"),
                branch_hint: None,
                waiting_count: 0,
                is_active: false,
                is_live: false,
            },
        ];

        let (buf, _) = render_to_buffer_and_cursor(&mut state, 80, 24);
        let screen = (0..24)
            .map(|y| get_line(&buf, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            screen.contains("1") && screen.contains("vix") && screen.contains("main"),
            "expected recent workspace row 1: {screen}"
        );
        assert!(
            screen.contains("waiting"),
            "expected waiting badge on recent workspace row: {screen}"
        );
        assert!(
            screen.contains("2") && screen.contains("docs"),
            "expected recent workspace row 2: {screen}"
        );
        assert!(
            screen.contains("spc fw") && screen.contains("workspaces"),
            "expected spc fw workspaces hint on welcome footer: {screen}"
        );

        // Short terminal gracefully collapses without panicking.
        let (short_buf, _) = render_to_buffer_and_cursor(&mut state, 60, 9);
        let _ = short_buf;
    }

    #[test]
    fn render_hub_displays_cross_workspace_global_toast_banner() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root1 = std::env::temp_dir().join(format!("vix_gtoast_ws1_{ts}"));
        let root2 = std::env::temp_dir().join(format!("vix_gtoast_ws2_{ts}"));
        std::fs::create_dir_all(&root1).unwrap();
        std::fs::create_dir_all(&root2).unwrap();

        let mut ws1 = AppState::new_in(root1.clone(), vec![VixBuffer::empty()], &Config::default());
        let mut s1 =
            vix_core::TerminalSession::new_headless(80, 24, "claude", vix_core::BufferKind::Agent);
        s1.feed_bytes(b"\x1b]7501;state=blocked;app=claude;msg=Approve tool\x07");
        ws1.attach_terminal_session(s1, None);
        ws1.attention_toast = Some(vix_core::AttentionToast {
            doc_id: vix_core::DocId(1),
            kind: vix_core::AttentionKind::Permission,
            title: "claude".into(),
            message: "Approve tool".into(),
        });

        let mut hub = vix_core::WorkspaceHub::from_single(ws1);
        hub.dispatch(Command::AddWorkspace {
            path: root2.clone(),
        });
        assert!(hub.active().attention_toast.is_none());
        let _ = hub.poll_background();
        assert!(hub.global_toast().is_some());

        let buf = render_hub_to_buffer(&hub, 100, 24);
        let screen = (0..24)
            .map(|y| get_line(&buf, y))
            .collect::<Vec<_>>()
            .join("\n");
        let ws1_name = root1.file_name().unwrap().to_string_lossy();
        assert!(
            screen.contains(&format!("[{ws1_name}]")),
            "expected global toast [<ws_name>] prefix: {screen}"
        );
        assert!(
            screen.contains("<leader>fw:switch"),
            "expected <leader>fw:switch hint in global toast: {screen}"
        );

        let _ = std::fs::remove_dir_all(&root1);
        let _ = std::fs::remove_dir_all(&root2);
    }

    fn render_to_buffer(state: &AppState, width: u16, height: u16) -> ratatui::buffer::Buffer {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        let theme = Theme::default();
        terminal
            .draw(|frame| {
                render(frame, state, &theme);
            })
            .unwrap();
        terminal.backend().buffer().clone()
    }

    #[test]
    fn render_workspaces_sidebar_and_new_worktree_modal_and_tiny_terminal_safety() {
        use vix_core::workspaces_sidebar::{WorkspacesPrompt, WorkspacesPromptKind};
        use vix_core::{
            PromptState, WorkspaceId, WorkspaceKind, WorkspaceRecord, WorktreeBaseMode,
        };

        let mut state = AppState::new(VixBuffer::empty(), &Config::default());
        state.sidebar = vix_core::SidebarKind::Workspaces;
        state.mode = Mode::WorkspacesSidebar;

        let main_id = WorkspaceId::from_path(std::path::Path::new("/tmp/vix-ws-main"));
        let wt_id = WorkspaceId::from_path(std::path::Path::new("/tmp/vix-ws-wt"));
        let records = vec![
            WorkspaceRecord {
                id: main_id.clone(),
                name: "项目🚀".to_string(),
                root_dir: std::path::PathBuf::from("/tmp/vix-ws-main"),
                kind: WorkspaceKind::Local,
                pinned: true,
                last_opened_unix: 20,
                branch_hint: Some("main".to_string()),
            },
            WorkspaceRecord {
                id: wt_id.clone(),
                name: "feat-中文".to_string(),
                root_dir: std::path::PathBuf::from("/tmp/vix-ws-wt"),
                kind: WorkspaceKind::Worktree {
                    parent_repo: std::path::PathBuf::from("/tmp/vix-ws-main"),
                },
                pinned: false,
                last_opened_unix: 10,
                branch_hint: Some("feat/inbox".to_string()),
            },
        ];
        state.workspaces_sidebar.rebuild(
            &records,
            &main_id,
            std::slice::from_ref(&main_id),
            &[(wt_id, 2)],
        );

        let buf = render_to_buffer(&state, 100, 30);
        let screen = (0..30)
            .map(|y| get_line(&buf, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            screen.contains("  ws  files  git  inbox"),
            "expected 4-tab header in sidebar: {screen}"
        );
        assert!(
            screen.contains("  projects"),
            "expected calm lowercase projects header: {screen}"
        );
        assert!(
            screen.contains("2 waiting"),
            "expected waiting count on worktree row: {screen}"
        );
        assert!(
            !screen.contains("────"),
            "sidebar must not contain ASCII dash dividers: {screen}"
        );

        let mut prompt = PromptState::new();
        prompt.open("feat/new-branch");
        state.workspaces_sidebar.prompt = Some(WorkspacesPrompt {
            kind: WorkspacesPromptKind::NewWorktree {
                main_checkout: std::path::PathBuf::from("/tmp/vix-ws-main"),
                head_branch: Some("main".to_string()),
                has_origin_main: true,
                base_mode: WorktreeBaseMode::Head,
            },
            prompt,
        });

        let modal_buf = render_to_buffer(&state, 100, 30);
        let modal_screen = (0..30)
            .map(|y| get_line(&modal_buf, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            modal_screen.contains("Base: HEAD (main)"),
            "expected HEAD base line in NewWorktree modal: {modal_screen}"
        );
        assert!(
            modal_screen.contains("tab") && modal_screen.contains("ctrl+a"),
            "expected key hints in NewWorktree modal: {modal_screen}"
        );

        // Tiny terminal safety: never panic on 0x0, 14x4, 20x6
        for (w, h) in [(0, 0), (14, 4), (20, 6)] {
            let _ = render_to_buffer(&state, w, h);
        }
    }

    #[test]
    fn render_global_agent_inbox_shows_workspace_tag_and_expands_waiting_subtitle() {
        use vix_core::agents_panel::{InboxScope, SessionEntry};
        use vix_core::{AgentState, AttentionKind, BufferKind, DocId, WorkspaceId};

        let mut state = AppState::new(VixBuffer::empty(), &Config::default());
        state.sidebar = vix_core::SidebarKind::Agents;
        state.mode = Mode::AgentsSidebar;
        state.agents_panel.scope = InboxScope::AllWorkspaces;
        state.agents_panel.entries = vec![
            SessionEntry {
                workspace_id: WorkspaceId::from_path(std::path::Path::new("/tmp/ws-1")),
                workspace_name: "api".to_string(),
                is_current_workspace: false,
                doc_id: DocId(10),
                kind: BufferKind::Agent,
                title: "claude".to_string(),
                status: AgentState::Blocked,
                attention_kind: Some(AttentionKind::Permission),
                status_msg: Some("Approve bash command?".to_string()),
                progress: None,
                needs_attention: true,
                exited: None,
                resumable: false,
                is_active: false,
            },
            SessionEntry {
                workspace_id: WorkspaceId::from_path(std::path::Path::new("/tmp/ws-2")),
                workspace_name: "web".to_string(),
                is_current_workspace: true,
                doc_id: DocId(11),
                kind: BufferKind::Agent,
                title: "codex".to_string(),
                status: AgentState::Working,
                attention_kind: None,
                status_msg: Some("Running tests".to_string()),
                progress: Some(50),
                needs_attention: false,
                exited: None,
                resumable: false,
                is_active: true,
            },
        ];

        let buf = render_to_buffer(&state, 100, 24);
        let screen = (0..24)
            .map(|y| get_line(&buf, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            screen.contains("  waiting for input"),
            "expected calm lowercase waiting for input header: {screen}"
        );
        assert!(
            screen.contains("  active"),
            "expected calm lowercase active header: {screen}"
        );
        assert!(
            screen.contains("api"),
            "expected workspace tag 'api' in AllWorkspaces scope: {screen}"
        );
        assert!(
            screen.contains("Approve bash command?"),
            "expected expanded waiting subtitle: {screen}"
        );
    }

    #[test]
    fn render_preview_pane_shows_italic_tab_and_preview_split_header_badge() {
        let mut state = AppState::new(
            VixBuffer::from_text("line1\nline2\n", Some(PathBuf::from("main.rs"))),
            &Config::default(),
        );
        let tmp_dir = std::env::temp_dir().join("vix_render_preview_test");
        let _ = std::fs::create_dir_all(&tmp_dir);
        let preview_path = tmp_dir.join("notes.rs");
        std::fs::write(&preview_path, "preview1\npreview2\n").unwrap();

        state.open_file_in_right_preview(
            state.active_pane,
            vix_core::TerminalFileTarget {
                path: preview_path,
                line: Some(2),
                col: None,
            },
        );
        state.tabline = true;

        let buf = render_to_buffer(&state, 100, 24);
        let tab_line = get_line(&buf, 0);
        assert!(
            tab_line.contains("notes.rs"),
            "expected preview file in tabline: {tab_line}"
        );
        let notes_col = tab_line.find("notes.rs").unwrap() as u16;
        assert!(
            buf[(notes_col, 0)].modifier.contains(Modifier::ITALIC),
            "expected preview tab label to be italicized"
        );

        let screen = (0..24)
            .map(|y| get_line(&buf, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            screen.contains("preview  q:close"),
            "expected preview split header badge: {screen}"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn inbox_sidebar_renders_untruncated_attention_dot_and_single_waiting_header() {
        let mut state = AppState::new(VixBuffer::empty(), &Config::default());
        state.sidebar = vix_core::SidebarKind::Agents;
        state.explorer.visible = false;
        state.mode = Mode::AgentsSidebar;

        let mk = |doc_id: usize, title: &str, status: vix_core::AgentState, attn: bool| {
            vix_core::agents_panel::SessionEntry {
                workspace_id: vix_core::WorkspaceId("ws1".to_string()),
                workspace_name: "ws1".to_string(),
                is_current_workspace: true,
                doc_id: vix_core::DocId(doc_id),
                kind: vix_core::BufferKind::Agent,
                title: title.to_string(),
                status,
                attention_kind: None,
                status_msg: None,
                progress: None,
                needs_attention: attn,
                exited: None,
                resumable: false,
                is_active: false,
            }
        };

        state.agents_panel.rebuild(&[
            mk(1, "blocked-agent", vix_core::AgentState::Blocked, false),
            mk(2, "working-agent", vix_core::AgentState::Working, false),
            mk(3, "idle-attn-agent", vix_core::AgentState::Idle, true),
        ]);

        let buf = render_to_buffer(&state, 100, 24);
        let tab_row = get_line(&buf, 1);
        assert!(
            tab_row.contains("inbox •"),
            "expected untruncated 'inbox •' in sidebar tab row: {tab_row:?}"
        );

        let lines: Vec<String> = (0..24).map(|y| get_line(&buf, y)).collect();
        let waiting_headers = lines
            .iter()
            .filter(|l| l.contains("waiting for input"))
            .count();
        assert_eq!(
            waiting_headers,
            1,
            "expected exactly one 'waiting for input' section header, got {waiting_headers}:\n{}",
            lines.join("\n")
        );
    }

    #[test]
    fn leader_pending_reveals_1_to_9_jump_markers_on_tabline_and_hides_otherwise() {
        use vix_core::{KeyCode, KeyEvent, Modifiers};

        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base_dir = std::env::temp_dir().join(format!("vix_tui_leader_tabs_{ts}"));
        let dir = base_dir.join("workspace");
        std::fs::create_dir_all(&dir).unwrap();
        let alpha_path = dir.join("alpha.rs");
        let beta_path = dir.join("beta.rs");
        let gamma_path = dir.join("gamma.rs");
        std::fs::write(&alpha_path, "one\n").unwrap();
        std::fs::write(&beta_path, "two\n").unwrap();
        std::fs::write(&gamma_path, "three\n").unwrap();

        let (b1, _) = VixBuffer::open_or_new(&alpha_path).unwrap();
        let mut state = AppState::new_in(dir.clone(), vec![b1], &Config::default());
        state.dispatch(Command::TabNew {
            path: Some(beta_path),
        });
        state.dispatch(Command::TabNew {
            path: Some(gamma_path),
        });
        state.dispatch(Command::SelectTabByIndex(1));
        let theme = Theme::default();

        // Default Normal mode: tabline shows filenames without "1 ", "2 ", "3 " jump badges.
        let buf = render_to_buffer(&state, 100, 24);
        let top_row = get_line(&buf, 0);
        assert!(
            top_row.contains("alpha.rs"),
            "expected alpha.rs in top row: {top_row:?}"
        );
        assert!(
            !top_row.contains("1 "),
            "did not expect '1 ' badge before pressing <leader>: {top_row:?}"
        );

        // Pressing `g`, `d`, or `Ctrl+w` must NOT reveal jump markers.
        for key in [
            KeyEvent::plain(KeyCode::Char('g')),
            KeyEvent::plain(KeyCode::Char('d')),
            KeyEvent::new(KeyCode::Char('w'), Modifiers::CTRL),
        ] {
            state.handle_key(key);
            assert!(!state.is_leader_pending());
            let row = get_line(&render_to_buffer(&state, 100, 24), 0);
            assert!(
                !row.contains("1 "),
                "non-leader prefix must not show '1 ' badge: {row:?}"
            );
            state.handle_key(KeyEvent::plain(KeyCode::Esc));
        }

        // Press <Space> -> reveals bold command_accent "1 ", "2 ", "3 " before tab names.
        state.handle_key(KeyEvent::plain(KeyCode::Char(' ')));
        assert!(state.is_leader_pending());
        let leader_buf = render_to_buffer(&state, 100, 24);
        let leader_row = get_line(&leader_buf, 0);
        let idx1 = leader_row
            .find("1 ")
            .unwrap_or_else(|| panic!("expected '1 ' badge in {leader_row:?}"));
        let idx_alpha = leader_row
            .find("alpha.rs")
            .unwrap_or_else(|| panic!("expected alpha.rs in {leader_row:?}"));
        let idx2 = leader_row
            .find("2 ")
            .unwrap_or_else(|| panic!("expected '2 ' badge in {leader_row:?}"));
        let idx_beta = leader_row
            .find("beta.rs")
            .unwrap_or_else(|| panic!("expected beta.rs in {leader_row:?}"));
        let idx3 = leader_row
            .find("3 ")
            .unwrap_or_else(|| panic!("expected '3 ' badge in {leader_row:?}"));
        let idx_gamma = leader_row
            .find("gamma.rs")
            .unwrap_or_else(|| panic!("expected gamma.rs in {leader_row:?}"));
        assert!(
            idx1 < idx_alpha
                && idx_alpha < idx2
                && idx2 < idx_beta
                && idx_beta < idx3
                && idx3 < idx_gamma
        );

        // Verify badge styling is bold theme.command_accent.
        let badge_col = leader_row[..idx1]
            .chars()
            .map(|c| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0))
            .sum::<usize>() as u16;
        let badge_cell = leader_buf.cell((badge_col, 0)).unwrap();
        assert_eq!(badge_cell.symbol(), "1");
        assert_eq!(badge_cell.fg, theme.command_accent);
        assert!(badge_cell.modifier.contains(ratatui::style::Modifier::BOLD));

        // Tiny widths must never panic while leader is pending.
        let _ = render_to_buffer(&state, 0, 0);
        let _ = render_to_buffer(&state, 8, 4);

        // Pressing `2` jumps to Tab 2 (`beta.rs`), clears leader pending, and hides badges again.
        state.handle_key(KeyEvent::plain(KeyCode::Char('2')));
        assert!(!state.is_leader_pending());
        assert_eq!(
            state
                .tab_summaries()
                .iter()
                .find(|s| s.is_active)
                .map(|s| s.display_name.as_str()),
            Some("beta.rs")
        );
        let after_row = get_line(&render_to_buffer(&state, 100, 24), 0);
        assert!(
            !after_row.contains("1 ") && !after_row.contains("2 "),
            "expected badges hidden after jumping to tab 2: {after_row:?}"
        );

        // With 12 open tabs, badges cap cleanly at 1..=9 (no "10 ").
        let mut many_state =
            AppState::new_in(dir.clone(), vec![VixBuffer::empty()], &Config::default());
        for i in 2..=12 {
            let p = dir.join(format!("f{i}.rs"));
            std::fs::write(&p, "").unwrap();
            many_state.dispatch(Command::TabNew { path: Some(p) });
        }
        many_state.dispatch(Command::SelectTabByIndex(1));
        many_state.handle_key(KeyEvent::plain(KeyCode::Char(' ')));
        assert!(many_state.is_leader_pending());
        let wide_row = get_line(&render_to_buffer(&many_state, 240, 24), 0);
        assert!(
            wide_row.contains("9 "),
            "expected '9 ' badge in {wide_row:?}"
        );
        assert!(
            !wide_row.contains("10 "),
            "must cap jump markers at 9, got {wide_row:?}"
        );

        let _ = std::fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn render_tabline_displays_task_tabs_split_counts_zoom_custom_titles_and_dirty_agent_splits() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("vix_tui_task_tabs_zoom_{ts}"));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let lib_path = dir.join("src/lib.rs");
        let main_path = dir.join("src/main.rs");
        std::fs::write(&lib_path, "pub fn alpha() {}\n").unwrap();
        std::fs::write(&main_path, "fn main() {}\n").unwrap();

        let mut state = AppState::new_in(dir.clone(), vec![VixBuffer::empty()], &Config::default());
        let mut agent =
            vix_core::TerminalSession::new_headless(80, 24, "claude", vix_core::BufferKind::Agent);
        agent.meta.title = Some("claude".to_string());
        state.attach_terminal_session(agent, None);
        let agent_pane = state.active_pane;

        // Vertical split inside Tab 1 editing dirty `src/lib.rs`, then focus back to `claude`.
        state.dispatch(Command::ExitTerminalMode);
        state.dispatch(Command::SplitPane {
            axis: vix_core::SplitAxis::Vertical,
            path: Some(lib_path),
        });
        state.dispatch(Command::EnterInsertMode(
            vix_core::InsertPosition::BeforeCursor,
        ));
        state.dispatch(Command::InsertChar('/'));
        state.dispatch(Command::ExitInsertMode);
        assert!(state.is_dirty());
        state.focus_pane(agent_pane);

        // Tab 2: `:tabnew src/main.rs` + `:tabr review-pass`
        state.dispatch(Command::TabNew {
            path: Some(main_path),
        });
        state.dispatch(Command::TabRename("review-pass".to_string()));
        state.dispatch(Command::SelectTabByIndex(1));

        let buf = render_to_buffer(&state, 110, 24);
        let row0 = get_line(&buf, 0);
        assert!(
            row0.contains("claude") && row0.contains("•") && row0.contains("+1"),
            "expected Tab 1 pill to show 'claude', dirty '•', and '+1': {row0:?}"
        );
        assert!(
            !row0.contains("lib.rs"),
            "splits inside Tab 1 must NEVER add a second top-bar tab: {row0:?}"
        );
        assert!(
            row0.contains("review-pass"),
            "expected custom title 'review-pass' verbatim in Tab 2 pill: {row0:?}"
        );

        // Unzoomed Tab 1 shows vertical divider `▏` between `claude` and `lib.rs`.
        let ws_rows_unzoomed: String = (1..22)
            .map(|y| get_line(&buf, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            ws_rows_unzoomed.contains('▏'),
            "expected '▏' split divider when unzoomed:\n{ws_rows_unzoomed}"
        );

        // Toggle zoom (`Command::ToggleZoomPane`) in Tab 1.
        state.dispatch(Command::ToggleZoomPane);
        assert!(state.is_active_pane_zoomed());
        crate::sync_viewport(&mut state, Rect::new(0, 0, 110, 24));

        let zoomed_buf = render_to_buffer(&state, 110, 24);
        let zoomed_row0 = get_line(&zoomed_buf, 0);
        let zoomed_row1 = get_line(&zoomed_buf, 1);
        assert!(
            zoomed_row0.contains("⤢"),
            "expected '⤢' zoom suffix in Tab 1 pill: {zoomed_row0:?}"
        );
        assert!(
            zoomed_row1.starts_with("▎ ") && zoomed_row1.contains("⤢ zoomed · spc z"),
            "expected zoomed split header on row 1 with '▎ ' and '⤢ zoomed · spc z', got: {zoomed_row1:?}"
        );
        let ws_rows_zoomed: String = (1..22)
            .map(|y| get_line(&zoomed_buf, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !ws_rows_zoomed.contains('▏'),
            "zoomed workspace must show ONLY 1 pane at full width with no '▏' divider:\n{ws_rows_zoomed}"
        );

        // ASCII icon mode renders `[Z]` on tab pill and `[zoom] spc z` on zoomed split header.
        state.icon_style = "ascii".to_string();
        let ascii_buf = render_to_buffer(&state, 110, 24);
        let ascii_row0 = get_line(&ascii_buf, 0);
        let ascii_row1 = get_line(&ascii_buf, 1);
        assert!(
            ascii_row0.contains("[Z]") && ascii_row0.contains("*"),
            "expected '[Z]' and '*' in ascii tab pill: {ascii_row0:?}"
        );
        assert!(
            ascii_row1.starts_with("▎ ") && ascii_row1.contains("[zoom] spc z"),
            "expected '[zoom] spc z' on ascii zoomed header: {ascii_row1:?}"
        );

        // Tiny terminal safety while zoomed (`0x0`, `6x3`).
        for (w, h) in [(0u16, 0u16), (6, 3)] {
            crate::sync_viewport(&mut state, Rect::new(0, 0, w, h));
            let _ = render_to_buffer(&state, w, h);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sidebar_filter_renders_slash_bar_and_steady_bar_cursor_without_shifting_body() {
        use vix_core::{KeyCode, KeyEvent};
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("vix_tui_sidebar_filter_{ts}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(dir.join("other.rs"), "fn other() {}\n").unwrap();

        let mut state = AppState::new_in(dir.clone(), vec![VixBuffer::empty()], &Config::default());
        state.explorer.set_root(dir.clone());

        // Open Explorer via <leader>e
        state.handle_key(KeyEvent::plain(KeyCode::Char(' ')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('e')));
        assert_eq!(state.mode, Mode::Explorer);

        let area = Rect::new(0, 0, 100, 24);
        crate::sync_viewport(&mut state, area);
        let areas = compute_workspace_areas_full(area, true, state.tabline);
        let exp_rect = areas.explorer.unwrap();
        let sl = compute_sidebar_layout(exp_rect, state.transparent_bg);
        let body_h_before = sl.body.height;
        assert_eq!(state.explorer.viewport_height, body_h_before as usize);

        // Press '/', type "main"
        state.handle_key(KeyEvent::plain(KeyCode::Char('/')));
        for ch in "main".chars() {
            state.handle_key(KeyEvent::plain(KeyCode::Char(ch)));
        }
        assert!(state.is_sidebar_filter_editing());
        assert_eq!(
            crate::terminal::cursor_style_for_state(&state),
            crossterm::cursor::SetCursorStyle::SteadyBar
        );

        let buf = render_to_buffer(&state, 100, 24);
        let filter_y = sl
            .filter_row
            .expect("filter_row must be Some for height >= 3")
            .y;
        assert_eq!(filter_y, sl.tabs_row.unwrap().y + 1);
        let filter_line = get_line(&buf, filter_y);
        assert!(
            filter_line.contains("/ main"),
            "expected '/ main' on filter_row, got: {filter_line:?}"
        );
        assert_eq!(sl.body.height, body_h_before);
        assert_eq!(state.explorer.viewport_height, sl.body.height as usize);

        // Press Enter -> locked [NAV], cursor returns to SteadyBlock, '/ main' stays visible
        state.handle_key(KeyEvent::plain(KeyCode::Enter));
        assert!(!state.is_sidebar_filter_editing());
        assert_eq!(
            crate::terminal::cursor_style_for_state(&state),
            crossterm::cursor::SetCursorStyle::SteadyBlock
        );
        let locked_buf = render_to_buffer(&state, 100, 24);
        let locked_line = get_line(&locked_buf, filter_y);
        assert!(
            locked_line.contains("/ main"),
            "expected '/ main' to stay visible after Enter, got: {locked_line:?}"
        );

        // Long query (> sidebar width) scrolls horizontally so edited tail stays visible
        state.handle_key(KeyEvent::plain(KeyCode::Char('/')));
        let long_query = "abcdefghijklmnopqrstuvwxyz12345TAIL";
        for ch in long_query.chars() {
            state.handle_key(KeyEvent::plain(KeyCode::Char(ch)));
        }
        let wide_buf = render_to_buffer(&state, 100, 24);
        let wide_line = get_line(&wide_buf, filter_y);
        assert!(
            wide_line.contains("TAIL"),
            "expected scrolled filter row to show 'TAIL', got: {wide_line:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn explorer_renders_copy_and_cut_badges_and_survives_tiny_terminals() {
        use vix_core::{KeyCode, KeyEvent};
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("vix_tui_explorer_clip_{ts}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("alpha.rs"), "fn alpha() {}\n").unwrap();

        let mut state = AppState::new_in(dir.clone(), vec![VixBuffer::empty()], &Config::default());
        state.explorer.set_root(dir.clone());
        state.handle_key(KeyEvent::plain(KeyCode::Char(' ')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('e')));
        assert_eq!(state.mode, Mode::Explorer);

        // Yank ('y') -> renders [copy]
        state.handle_key(KeyEvent::plain(KeyCode::Char('y')));
        let copy_buf = render_to_buffer(&state, 100, 24);
        let copy_text: String = (0..24)
            .map(|y| get_line(&copy_buf, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            copy_text.contains("[copy]"),
            "expected '[copy]' badge in Explorer, got:\n{copy_text}"
        );

        // Cut ('x') -> renders [cut]
        state.handle_key(KeyEvent::plain(KeyCode::Char('x')));
        let cut_buf = render_to_buffer(&state, 100, 24);
        let cut_text: String = (0..24)
            .map(|y| get_line(&cut_buf, y))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            cut_text.contains("[cut]"),
            "expected '[cut]' badge in Explorer, got:\n{cut_text}"
        );

        // Tiny terminals must never panic
        for (w, h) in [(0, 0), (4, 2), (20, 4)] {
            let _ = render_to_buffer(&state, w, h);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn compute_tabline_hit_layout_matches_rendered_pills_across_sidebar_overflow_and_tiny_rects() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("vix_tui_hit_layout_{ts}"));
        std::fs::create_dir_all(&dir).unwrap();
        for i in 1..=6 {
            std::fs::write(dir.join(format!("tab_{i}.rs")), format!("// {i}\n")).unwrap();
        }

        let (b1, _) = VixBuffer::open_or_new(&dir.join("tab_1.rs")).unwrap();
        let mut state = AppState::new_in(dir.clone(), vec![b1], &Config::default());
        for i in 2..=6 {
            state.dispatch(Command::TabNew {
                path: Some(dir.join(format!("tab_{i}.rs"))),
            });
        }
        state.dispatch(Command::TabRename("日本語🚀".to_string())); // Tab 6 custom CJK+emoji title
        state.dispatch(Command::SelectTabByIndex(1));

        let theme = Theme::default();

        // 1) Wide without sidebar: active pill (index 1) cells match `bg_base` on every column in `[start, end)`.
        let wide_w = 140u16;
        let buf_wide = render_to_buffer(&state, wide_w, 24);
        let hit_wide = compute_tabline_hit_layout(&state, &theme, Rect::new(0, 0, wide_w, 1));
        assert!(hit_wide.prefix_end_col > 0);
        assert_eq!(hit_wide.pills[0].0, hit_wide.prefix_end_col);
        assert_eq!(hit_wide.pills[0].2, 1);
        for x in 0..wide_w {
            let is_active_bg = buf_wide.cell((x, 0)).unwrap().bg == theme.bg_base;
            let in_first_pill = x >= hit_wide.pills[0].0 && x < hit_wide.pills[0].1;
            assert_eq!(
                is_active_bg, in_first_pill,
                "active pill bg mismatch at col {x}: pills={:?}",
                hit_wide.pills
            );
        }

        // 2) With Explorer sidebar open: `prefix_end_col` aligns to 28-col sidebar width and active pill matches.
        state.open_explorer_at(dir.clone());
        let buf_sb = render_to_buffer(&state, wide_w, 24);
        let hit_sb = compute_tabline_hit_layout(&state, &theme, Rect::new(0, 0, wide_w, 1));
        assert_eq!(hit_sb.prefix_end_col, 28);
        assert_eq!(hit_sb.pills[0].0, 28);
        for x in 0..wide_w {
            let is_active_bg = buf_sb.cell((x, 0)).unwrap().bg == theme.bg_base;
            let in_first_pill = x >= hit_sb.pills[0].0 && x < hit_sb.pills[0].1;
            assert_eq!(is_active_bg, in_first_pill, "sidebar col {x}");
        }

        // 3) Select Tab 6 on a narrower terminal so `start_tab > 0` (`… ` overflow indicator):
        //    active pill (index 6) columns in `compute_tabline_hit_layout` still match `bg_base` to the exact column!
        state.dispatch(Command::SelectTabByIndex(6));
        let med_w = 72u16;
        let buf_overflow = render_to_buffer(&state, med_w, 24);
        let hit_overflow = compute_tabline_hit_layout(&state, &theme, Rect::new(0, 0, med_w, 1));
        let row0_overflow = get_line(&buf_overflow, 0);
        assert!(
            row0_overflow.contains("… "),
            "expected '… ' overflow indicator when active tab is scrolled right: {row0_overflow:?}"
        );
        let active_pill = hit_overflow
            .pills
            .iter()
            .copied()
            .find(|&(_, _, idx)| idx == 6)
            .expect("expected active Tab 6 pill in hit layout");
        for x in 0..med_w {
            let prev_is_wide = x > 0
                && unicode_width::UnicodeWidthStr::width(
                    buf_overflow.cell((x - 1, 0)).unwrap().symbol(),
                ) > 1;
            if prev_is_wide {
                continue;
            }
            let is_active_bg = buf_overflow.cell((x, 0)).unwrap().bg == theme.bg_base;
            let in_active_pill = x >= active_pill.0 && x < active_pill.1;
            assert_eq!(
                is_active_bg, in_active_pill,
                "overflow active pill col {x}: active_pill={active_pill:?}, row0={row0_overflow:?}"
            );
        }

        // 4) Empty/tiny rects never panic and stay clamped.
        assert_eq!(
            compute_tabline_hit_layout(&state, &theme, Rect::new(5, 0, 0, 1)),
            TablineHitLayout {
                prefix_end_col: 5,
                pills: Vec::new(),
            }
        );

        // 5) Wide CJK glyph that cannot fit before '…' on a 4-col ASCII tabline leaves
        //    rendered width = 3 ("  …"), so pill end col must be clipped to 3 (not 4).
        let mut cjk_state = AppState::new(VixBuffer::empty(), &Config::default());
        cjk_state.icon_style = "ascii".to_string();
        cjk_state.dispatch(Command::TabRename("界".to_string()));
        let hit_cjk = compute_tabline_hit_layout(&cjk_state, &theme, Rect::new(0, 0, 4, 1));
        assert_eq!(hit_cjk.pills, vec![(0, 3, 1)]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn render_ui_frame_json_delta_wire_round_trip_matches_in_process_render_cell_for_cell() {
        use vix_core::command::VisualKind;
        use vix_core::ui_frame::serde_json;
        use vix_core::{
            AgentState, AttentionKind, BufferKind, ClientFrameCache, DaemonFrameEncoder,
            DiagnosticSeverity, DiffDisplayRow, DiffDisplayRowKind, DiffLineKind, DocId,
            GitDiffFile, GitDiffLine, GitFileEntry, GitHunk, GitSection, GlobalSearchHit,
            InboxScope, KeyCode, KeyEvent, LayoutRect, LspDiagnostic, LspPosition, LspRange,
            Motion, PaneSlotDelta, PickerKind, PreviewLine, PromptState, ReviewSide,
            SearchDirection, SearchPreview, SearchTarget, SessionEntry, SplitAxis,
            TerminalCommentAnchor, TerminalSession, UiFrameDelta, WorkspaceBodyDelta, WorkspaceHub,
            WorkspaceId, WorkspaceKind, WorkspaceRecord, WorkspacesPrompt, WorkspacesPromptKind,
            WorktreeBaseMode,
        };

        struct TempDirGuard(std::path::PathBuf);

        impl TempDirGuard {
            fn new(prefix: &str) -> Self {
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                let dir =
                    std::env::temp_dir().join(format!("{prefix}_{}_{ts}", std::process::id()));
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

        let base_dir = TempDirGuard::new("vix_tui_uiframe_wire_parity");
        let ws_alpha = base_dir.path().join("alpha");
        let ws_beta = base_dir.path().join("beta");
        std::fs::create_dir_all(ws_alpha.join("src")).unwrap();
        std::fs::create_dir_all(&ws_beta).unwrap();

        let rust_path = ws_alpha.join("src/engine.rs");
        std::fs::write(
            &rust_path,
            "pub fn greet() {\n    let label = \"界 👨‍👩‍👧‍👦 target\";\n    let count = 42;\n}\n",
        )
        .unwrap();
        std::fs::write(ws_alpha.join("Cargo.toml"), "[package]\nname = \"alpha\"\n").unwrap();

        let mut encoder = DaemonFrameEncoder::new();
        let mut cache = ClientFrameCache::new();

        let mut assert_wire_parity =
            |hub: &mut WorkspaceHub, w: u16, h: u16, step_label: &str| -> bool {
                let lrect = LayoutRect {
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                };
                hub.sync_viewport_area(lrect);
                hub.active_mut().ensure_syntax_ready();

                let ui = hub.build_ui_frame(lrect);
                let delta = encoder.encode_delta(ui);
                let has_unchanged = matches!(
                    delta.body,
                    WorkspaceBodyDelta::Panes { ref panes, .. }
                        if panes.iter().any(|slot| matches!(slot, PaneSlotDelta::Unchanged { .. }))
                );

                let wire_bytes = serde_json::to_vec(&delta).unwrap();
                let decoded_delta: UiFrameDelta = serde_json::from_slice(&wire_bytes).unwrap();
                let cached_ui = cache.apply_delta(decoded_delta).unwrap().clone();

                assert_eq!(
                    crate::terminal::cursor_style_for_ui_frame(&cached_ui),
                    crate::terminal::cursor_style_for_state(hub.active()),
                    "cursor style mismatch at {step_label} ({w}x{h})"
                );

                let theme = crate::resolve_theme(hub.active());

                let mut term_expected = Terminal::new(TestBackend::new(w, h)).unwrap();
                term_expected
                    .set_cursor_position((u16::MAX, u16::MAX))
                    .unwrap();
                term_expected
                    .draw(|frame| render_hub(frame, hub, &theme))
                    .unwrap();

                let mut term_actual = Terminal::new(TestBackend::new(w, h)).unwrap();
                term_actual
                    .set_cursor_position((u16::MAX, u16::MAX))
                    .unwrap();
                term_actual
                    .draw(|frame| crate::render_ui_frame(frame, &cached_ui, &theme))
                    .unwrap();

                assert_eq!(
                    term_actual.get_cursor_position().unwrap(),
                    term_expected.get_cursor_position().unwrap(),
                    "cursor position mismatch at {step_label} ({w}x{h})"
                );

                let buf_exp = term_expected.backend().buffer();
                let buf_act = term_actual.backend().buffer();
                for y in 0..h {
                    for x in 0..w {
                        let ce = buf_exp.cell((x, y)).unwrap();
                        let ca = buf_act.cell((x, y)).unwrap();
                        assert_eq!(
                            (ca.symbol(), ca.fg, ca.bg, ca.modifier),
                            (ce.symbol(), ce.fg, ce.bg, ce.modifier),
                            "cell mismatch at ({x}, {y}) during {step_label} ({w}x{h})"
                        );
                    }
                }
                has_unchanged
            };

        // ------------------------------------------------------------------
        // Step A: Empty startup Welcome dashboard with recent workspaces.
        // ------------------------------------------------------------------
        let mut ws1 = AppState::new_in(
            ws_alpha.clone(),
            vec![VixBuffer::empty()],
            &Config::default(),
        );
        assert!(ws1.show_welcome());
        ws1.git.branch = "main".to_string();
        ws1.recent_workspaces_snapshot = vec![
            vix_core::workspace_hub::RecentWorkspaceEntry {
                id: WorkspaceId::from_path(&ws_alpha),
                name: "alpha".to_string(),
                root_dir: ws_alpha.clone(),
                branch_hint: Some("main".to_string()),
                waiting_count: 1,
                is_active: true,
                is_live: true,
            },
            vix_core::workspace_hub::RecentWorkspaceEntry {
                id: WorkspaceId::from_path(&ws_beta),
                name: "beta".to_string(),
                root_dir: ws_beta.clone(),
                branch_hint: Some("feat/wire".to_string()),
                waiting_count: 0,
                is_active: false,
                is_live: false,
            },
        ];
        let mut hub = WorkspaceHub::from_single(ws1);
        assert_wire_parity(&mut hub, 110, 28, "Step A: Welcome dashboard");

        // ------------------------------------------------------------------
        // Step B: Vertical split of dirty Rust file (CJK "界", ZWJ "👨‍👩‍👧‍👦",
        // visual selection, search match, matching brackets `{}`, diagnostic gutter)
        // + Agent terminal in Vi Copy Mode with inline comment strip & zoomed toggle.
        // ------------------------------------------------------------------
        hub.dispatch(Command::OpenFile {
            path: rust_path.clone(),
            force: true,
        });
        let editor_pane = hub.active().active_pane;
        // Make Rust buffer dirty at line start, then return to Normal
        hub.dispatch(Command::EnterInsertMode(InsertPosition::BeforeCursor));
        for ch in "/*dirty*/ ".chars() {
            hub.dispatch(Command::InsertChar(ch));
        }
        hub.dispatch(Command::ExitInsertMode);
        assert!(hub.active().is_dirty());

        // Add LSP diagnostics on lines 0 and 1
        hub.active_mut().lsp.diagnostics.insert(
            rust_path.clone(),
            vec![
                LspDiagnostic {
                    range: LspRange {
                        start: LspPosition {
                            line: 0,
                            character: 0,
                        },
                        end: LspPosition {
                            line: 0,
                            character: 5,
                        },
                    },
                    severity: Some(DiagnosticSeverity::Warning),
                    message: "check signature".to_string(),
                },
                LspDiagnostic {
                    range: LspRange {
                        start: LspPosition {
                            line: 1,
                            character: 8,
                        },
                        end: LspPosition {
                            line: 1,
                            character: 13,
                        },
                    },
                    severity: Some(DiagnosticSeverity::Error),
                    message: "unused label".to_string(),
                },
            ],
        );

        // Highlight search matches for "target"
        hub.dispatch(Command::EnterSearch(SearchDirection::Forward));
        for ch in "target".chars() {
            hub.dispatch(Command::SearchPushChar(ch));
        }
        hub.dispatch(Command::SubmitSearch);

        // Attach right vertical split: Agent terminal with inline comment strip in Vi Copy Mode
        let mut agent_session = TerminalSession::new_headless(50, 20, "claude", BufferKind::Agent);
        agent_session.meta.title = Some("claude".to_string());
        agent_session.feed_bytes(b"\x1b[32mAGENT_STEP_ONE\x1b[0m\r\nAGENT_STEP_TWO\r\n");
        agent_session.add_comment_anchor(TerminalCommentAnchor {
            comment_id: 1,
            monotonic_row: 0,
            end_monotonic_row: 0,
            detached: false,
            in_alt_screen: false,
            line_text: "AGENT_STEP_ONE".to_string(),
            body: "Verify multibyte CJK 界 and ZWJ 👨‍👩‍👧‍👦 handling in split".to_string(),
            resolved: false,
            delivered: true,
            author: "reviewer".to_string(),
            store_path: None,
        });
        hub.active_mut()
            .attach_terminal_session(agent_session, Some(SplitAxis::Vertical));
        let term_pane = hub.active().active_pane;
        hub.dispatch(Command::ExitTerminalMode);
        assert_wire_parity(
            &mut hub,
            110,
            28,
            "Step B1: Split dirty Rust + Agent Vi Copy Mode with inline comment",
        );

        // Focus editor pane, position cursor on `{` on line 0 for matching brackets `{}`
        hub.active_mut().focus_pane(editor_pane);
        hub.dispatch(Command::JumpToLine(1));
        hub.dispatch(Command::Motion {
            motion: Motion::LineEnd,
            count: None,
        });
        assert!(hub.active().active_matching_brackets().is_some());
        assert_wire_parity(
            &mut hub,
            110,
            28,
            "Step B2: Editor matching brackets (Agent pane Unchanged delta)",
        );

        // Visual selection across line 1 containing CJK "界" and ZWJ "👨‍👩‍👧‍👦"
        hub.dispatch(Command::Move {
            dir: Direction::Down,
            count: 1,
        });
        hub.dispatch(Command::Motion {
            motion: Motion::LineStart,
            count: None,
        });
        hub.dispatch(Command::EnterVisual(VisualKind::Char));
        hub.dispatch(Command::Move {
            dir: Direction::Right,
            count: 22,
        });
        let saw_unchanged_b3 = assert_wire_parity(
            &mut hub,
            110,
            28,
            "Step B3: Visual selection over CJK & ZWJ (Agent pane Unchanged delta)",
        );
        assert!(
            saw_unchanged_b3,
            "expected untouched Agent split pane to transmit PaneSlotDelta::Unchanged"
        );
        hub.dispatch(Command::ExitVisual);

        // Focus Agent pane in Vi Copy Mode and toggle zoom on & off
        hub.active_mut().focus_pane(term_pane);
        hub.dispatch(Command::ToggleZoomPane);
        assert!(hub.active().is_active_pane_zoomed());
        assert_wire_parity(&mut hub, 110, 28, "Step B4: Agent Vi Copy Mode zoomed");
        hub.dispatch(Command::ToggleZoomPane);
        assert_wire_parity(&mut hub, 110, 28, "Step B5: Unzoomed split restored");

        // ------------------------------------------------------------------
        // Step C: Docked Sidebar (`Workspaces`, `Files` with `[cut]` badge +
        // active `/` filter bar, `Git` Continuous Diff with inline review comment,
        // `Agents` Global Inbox) + Global Attention Toast.
        // ------------------------------------------------------------------
        hub.dispatch(Command::AddWorkspace {
            path: ws_beta.clone(),
        });
        {
            let mut bg_agent = TerminalSession::new_headless(80, 24, "codex", BufferKind::Agent);
            bg_agent.feed_bytes(b"\x1b]7501;state=blocked;app=codex;msg=Approve patch?\x07");
            hub.active_mut().attach_terminal_session(bg_agent, None);
            hub.active_mut().attention_toast = Some(vix_core::AttentionToast {
                doc_id: DocId(1),
                kind: AttentionKind::Permission,
                title: "codex".to_string(),
                message: "Approve patch?".to_string(),
            });
        }
        // Switch back to ws_alpha so ws_beta's blocked agent surfaces as a GlobalAttentionToast
        hub.dispatch(Command::PrevWorkspace);
        let _ = hub.poll_background();
        assert!(
            hub.global_toast().is_some(),
            "expected cross-workspace GlobalAttentionToast"
        );

        // C1: Workspaces sidebar
        {
            let state = hub.active_mut();
            state.sidebar = vix_core::SidebarKind::Workspaces;
            state.mode = Mode::WorkspacesSidebar;
            let id_a = WorkspaceId::from_path(&ws_alpha);
            let id_b = WorkspaceId::from_path(&ws_beta);
            let records = vec![
                WorkspaceRecord {
                    id: id_a.clone(),
                    name: "alpha".to_string(),
                    root_dir: ws_alpha.clone(),
                    kind: WorkspaceKind::Local,
                    pinned: true,
                    last_opened_unix: 20,
                    branch_hint: Some("main".to_string()),
                },
                WorkspaceRecord {
                    id: id_b.clone(),
                    name: "beta".to_string(),
                    root_dir: ws_beta.clone(),
                    kind: WorkspaceKind::Worktree {
                        parent_repo: ws_alpha.clone(),
                    },
                    pinned: false,
                    last_opened_unix: 10,
                    branch_hint: Some("feat/wire".to_string()),
                },
            ];
            state.workspaces_sidebar.rebuild(
                &records,
                &id_a,
                &[id_a.clone(), id_b.clone()],
                &[(id_b, 1)],
            );
        }
        assert_wire_parity(
            &mut hub,
            115,
            28,
            "Step C1: Workspaces sidebar + Global Attention Toast",
        );

        // C2: Files sidebar with `[cut]` badge + active `/` filter bar
        {
            let state = hub.active_mut();
            state.explorer.set_root(ws_alpha.clone());
            state.open_explorer_at(ws_alpha.clone());
        }
        hub.handle_key(KeyEvent::plain(KeyCode::Char('x')));
        hub.handle_key(KeyEvent::plain(KeyCode::Char('/')));
        for ch in "src".chars() {
            hub.handle_key(KeyEvent::plain(KeyCode::Char(ch)));
        }
        assert!(hub.active().is_sidebar_filter_editing());
        assert_wire_parity(
            &mut hub,
            115,
            28,
            "Step C2: Files sidebar with [cut] badge + active / filter bar",
        );
        hub.handle_key(KeyEvent::plain(KeyCode::Enter));

        // C3: Git sidebar + Continuous Diff with inline review comment
        {
            let state = hub.active_mut();
            state.sidebar = vix_core::SidebarKind::Git;
            state.git.active = true;
            state.mode = Mode::GitDiff;
            state.git.branch = "main".to_string();
            state.git.review.add(
                "src/engine.rs".to_string(),
                1,
                ReviewSide::New,
                "+pub fn greet() {}".to_string(),
                "alice".to_string(),
                "Check UTF-8 cluster boundaries on CJK 界".to_string(),
            );
            state.git.total_additions = 2;
            state.git.total_deletions = 0;
            state.git.sidebar_items = vec![
                vix_core::GitSidebarItem::Header {
                    title: "Unstaged".to_string(),
                    count: 1,
                    section: GitSection::Unstaged,
                },
                vix_core::GitSidebarItem::File(GitFileEntry {
                    path: "src/engine.rs".to_string(),
                    status_char: 'M',
                    section: GitSection::Unstaged,
                }),
            ];
            state.git.diff_files = vec![GitDiffFile {
                path: "src/engine.rs".to_string(),
                old_path: None,
                section: GitSection::Unstaged,
                raw_header_lines: vec![],
                additions: 2,
                deletions: 0,
                hunks: vec![GitHunk {
                    header: "@@ -0,0 +1,2 @@".to_string(),
                    old_start: 0,
                    old_count: 0,
                    new_start: 1,
                    new_count: 2,
                    lines: vec![
                        GitDiffLine {
                            kind: DiffLineKind::Added,
                            old_line: None,
                            new_line: Some(1),
                            text: "+pub fn greet() {}".to_string(),
                        },
                        GitDiffLine {
                            kind: DiffLineKind::Added,
                            old_line: None,
                            new_line: Some(2),
                            text: "+// CJK 界 👨‍👩‍👧‍👦".to_string(),
                        },
                    ],
                }],
                is_binary: false,
            }];
            state.git.diff_rows = vec![
                DiffDisplayRow {
                    kind: DiffDisplayRowKind::FileHeader { file_idx: 0 },
                    path: "src/engine.rs".to_string(),
                    section: GitSection::Unstaged,
                    old_line: None,
                    new_line: None,
                },
                DiffDisplayRow {
                    kind: DiffDisplayRowKind::HunkHeader {
                        file_idx: 0,
                        hunk_idx: 0,
                    },
                    path: "src/engine.rs".to_string(),
                    section: GitSection::Unstaged,
                    old_line: None,
                    new_line: None,
                },
                DiffDisplayRow {
                    kind: DiffDisplayRowKind::Line {
                        file_idx: 0,
                        hunk_idx: 0,
                        line_idx: 0,
                    },
                    path: "src/engine.rs".to_string(),
                    section: GitSection::Unstaged,
                    old_line: None,
                    new_line: Some(1),
                },
                DiffDisplayRow {
                    kind: DiffDisplayRowKind::Comment { comment_id: 1 },
                    path: "src/engine.rs".to_string(),
                    section: GitSection::Unstaged,
                    old_line: None,
                    new_line: None,
                },
                DiffDisplayRow {
                    kind: DiffDisplayRowKind::Line {
                        file_idx: 0,
                        hunk_idx: 0,
                        line_idx: 1,
                    },
                    path: "src/engine.rs".to_string(),
                    section: GitSection::Unstaged,
                    old_line: None,
                    new_line: Some(2),
                },
            ];
            state.git.diff_cursor = 3;
        }
        assert_wire_parity(
            &mut hub,
            115,
            28,
            "Step C3: Git Continuous Diff with inline review comment + Global Toast",
        );

        // C4: Agents Global Inbox
        {
            let state = hub.active_mut();
            state.git.active = false;
            state.sidebar = vix_core::SidebarKind::Agents;
            state.mode = Mode::AgentsSidebar;
            state.agents_panel.scope = InboxScope::AllWorkspaces;
            state.agents_panel.entries = vec![
                SessionEntry {
                    workspace_id: WorkspaceId::from_path(&ws_beta),
                    workspace_name: "beta".to_string(),
                    is_current_workspace: false,
                    doc_id: DocId(10),
                    kind: BufferKind::Agent,
                    title: "codex".to_string(),
                    status: AgentState::Blocked,
                    attention_kind: Some(AttentionKind::Permission),
                    status_msg: Some("Approve patch?".to_string()),
                    progress: None,
                    needs_attention: true,
                    exited: None,
                    resumable: false,
                    is_active: false,
                },
                SessionEntry {
                    workspace_id: WorkspaceId::from_path(&ws_alpha),
                    workspace_name: "alpha".to_string(),
                    is_current_workspace: true,
                    doc_id: DocId(2),
                    kind: BufferKind::Agent,
                    title: "claude".to_string(),
                    status: AgentState::Working,
                    attention_kind: None,
                    status_msg: Some("Indexing symbols".to_string()),
                    progress: Some(75),
                    needs_attention: false,
                    exited: None,
                    resumable: true,
                    is_active: true,
                },
            ];
        }
        assert_wire_parity(
            &mut hub,
            115,
            28,
            "Step C4: Agents Global Inbox + Global Attention Toast",
        );

        // ------------------------------------------------------------------
        // Step D: Active modals (`Picker`, `GlobalSearch`, `HoverPopup`, and
        // `NewWorktree` floating prompt) + tiny terminal sizes (`0x0`, `4x2`, `12x5`).
        // ------------------------------------------------------------------
        // D1: Picker modal
        {
            let state = hub.active_mut();
            state.sidebar = vix_core::SidebarKind::None;
            state.explorer.visible = false;
            state.focus_pane(editor_pane);
            state.mode = Mode::Normal;
        }
        hub.dispatch(Command::OpenPicker(PickerKind::Buffers));
        hub.dispatch(Command::PickerPushChar('e'));
        assert_eq!(hub.active().mode, Mode::Picker);
        assert_wire_parity(&mut hub, 110, 28, "Step D1: Picker modal");
        hub.dispatch(Command::ClosePicker);

        // D2: GlobalSearch modal (both EDIT and NAV modes, testing both exact
        // `"target"` byte range and mid-ZWJ byte range cluster safety)
        {
            let state = hub.active_mut();
            state.open_global_search_in(ws_alpha.clone(), None);
            let gs = state.global_search.as_mut().unwrap();
            gs.prompt.open("target");
            let hit_line = "    let label = \"界 👨‍👩‍👧‍👦 target\";";
            let target_start = hit_line.find("target").unwrap();
            let target_range = (target_start, target_start + "target".len());
            let mid_zwj_range = (25, 31);
            gs.hits = vec![
                GlobalSearchHit {
                    target: SearchTarget::DiskFile {
                        path: rust_path.clone(),
                        rel_path: "src/engine.rs".to_string(),
                        line_byte_offset: 0,
                    },
                    line: 1,
                    match_byte_range: target_range,
                    line_text: hit_line.to_string(),
                    snippet_byte_offset: 0,
                    matched_text: "target".to_string(),
                },
                GlobalSearchHit {
                    target: SearchTarget::DiskFile {
                        path: rust_path.clone(),
                        rel_path: "src/engine.rs".to_string(),
                        line_byte_offset: 0,
                    },
                    line: 1,
                    match_byte_range: mid_zwj_range,
                    line_text: hit_line.to_string(),
                    snippet_byte_offset: 0,
                    matched_text: "👨‍👩‍👧‍👦".to_string(),
                },
            ];
            gs.preview = Some(SearchPreview {
                title: "src/engine.rs:2".to_string(),
                lines: vec![
                    PreviewLine {
                        line_num: 1,
                        text: "/*dirty*/ pub fn greet() {".to_string(),
                        is_match: false,
                        match_byte_range: None,
                    },
                    PreviewLine {
                        line_num: 2,
                        text: hit_line.to_string(),
                        is_match: true,
                        match_byte_range: Some(target_range),
                    },
                    PreviewLine {
                        line_num: 3,
                        text: hit_line.to_string(),
                        is_match: false,
                        match_byte_range: Some(mid_zwj_range),
                    },
                ],
            });
        }
        assert_wire_parity(&mut hub, 110, 28, "Step D2a: GlobalSearch EDIT modal");
        hub.dispatch(Command::GlobalSearchSetNavMode(true));
        assert_wire_parity(&mut hub, 110, 28, "Step D2b: GlobalSearch NAV modal");
        hub.dispatch(Command::CloseGlobalSearch);

        // D3: HoverPopup over active editor pane (both unfocused and focused)
        {
            let state = hub.active_mut();
            state.focus_pane(editor_pane);
            state.mode = Mode::Normal;
            state.hover_popup = Some(vix_core::lsp::ui_state::HoverPopupState {
                lines: vec![
                    "```rust".to_string(),
                    "pub fn greet()".to_string(),
                    "```".to_string(),
                    "Handles CJK 界 and ZWJ 👨‍👩‍👧‍👦 safely.".to_string(),
                ],
                scroll: 0,
                max_scroll: None,
                focused: false,
                anchor_line: 0,
                anchor_col: 0,
            });
        }
        assert_wire_parity(&mut hub, 110, 28, "Step D3a: HoverPopup unfocused");
        hub.active_mut().hover_popup.as_mut().unwrap().focused = true;
        assert_wire_parity(&mut hub, 110, 28, "Step D3b: HoverPopup focused");
        hub.active_mut().hover_popup = None;

        // D4: NewWorktree floating prompt + tiny terminal sizes (`0x0`, `4x2`, `12x5`)
        {
            let state = hub.active_mut();
            state.sidebar = vix_core::SidebarKind::Workspaces;
            state.mode = Mode::WorkspacesSidebar;
            let mut prompt = PromptState::new();
            prompt.open("feat/stateless-ui");
            state.workspaces_sidebar.prompt = Some(WorkspacesPrompt {
                kind: WorkspacesPromptKind::NewWorktree {
                    main_checkout: ws_alpha.clone(),
                    head_branch: Some("main".to_string()),
                    has_origin_main: true,
                    base_mode: WorktreeBaseMode::Head,
                },
                prompt,
            });
        }
        assert_wire_parity(&mut hub, 110, 28, "Step D4: NewWorktree floating prompt");

        for (tw, th) in [(0u16, 0u16), (4, 2), (12, 5)] {
            assert_wire_parity(
                &mut hub,
                tw,
                th,
                &format!("Step D5: Tiny terminal {tw}x{th}"),
            );
        }
    }
}
